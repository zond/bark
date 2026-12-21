//! The transport on Linux: BlueZ, the Linux Bluetooth daemon, driven over
//! the system D-Bus (BlueZ's `doc/org.bluez.*.rst`). Every call and every
//! error BlueZ answers is logged with `-v`, verbatim, so that a link that
//! fails can be read from the log.

use std::collections::HashMap;
use std::io::BufRead;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use zbus::blocking::{Connection, MessageIterator};
use zbus::message::Type;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zbus::MatchRule;

use crate::link::{id_of_name, uuid_text, Char, Error, Found, Link, Reach, Result, Transport};
use crate::person::hex;

const BLUEZ: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const SERVICE: &str = "org.bluez.GattService1";
const CHARACTERISTIC: &str = "org.bluez.GattCharacteristic1";
const AGENT_MANAGER: &str = "org.bluez.AgentManager1";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const OBJECTS: &str = "org.freedesktop.DBus.ObjectManager";

/// Where the tool's pairing agent lives on the bus.
const AGENT_PATH: &str = "/org/bark/agent";

/// The longest any call to BlueZ is waited for: a pairing, while the
/// person types the code. The Security Manager gives up 30 s after any
/// step (Vol 3 Part H §3.4), and a pairing has a few; four times that only
/// keeps the tool from waiting for ever. A read or a write BlueZ gives up
/// itself after the ATT transaction's 30 s (Vol 3 Part F §3.3.3).
const CALL_TIMEOUT: Duration = Duration::from_secs(4 * 30);

/// How long one attempt to connect is waited for, past which the tool
/// stops it. BlueZ bounds an attempt itself: the kernel gives the LE
/// channel BlueZ opens to the device 40 s to connect (Linux,
/// `L2CAP_CONN_TIMEOUT`), and BlueZ answers Connect once the attribute
/// table is discovered too ([`RESOLVE_WAIT`]). This waits for both, so
/// that BlueZ's own answer comes first. On the bench a connect to a node
/// 30 cm away took 9 to 25 s while another program's discovery ran on the
/// same controller (2026-11-21).
const CONNECT_WAIT: Duration = Duration::from_secs(40 + 30);

/// How long the GATT discovery may take after the link is up. BlueZ
/// discovers the whole table before it says the services are resolved;
/// the node's table is three services, a few round trips.
const RESOLVE_WAIT: Duration = Duration::from_secs(30);

/// How often a scan asks whether it has heard enough while nothing new
/// comes: a tenth of an advertising interval.
const SCAN_TICK: Duration = Duration::from_millis(100);

type Props = HashMap<String, OwnedValue>;
type Interfaces = HashMap<String, Props>;
type Objects = HashMap<OwnedObjectPath, Interfaces>;

/// A signal BlueZ sent: an object added, or its properties changed.
enum Signal {
    Added(OwnedObjectPath, Interfaces),
    Changed(OwnedObjectPath, String, Props, Option<Sent>),
}

/// Where a message stands among those its sender sent: a connection
/// numbers each message it sends with a serial, counting up (D-Bus
/// Specification, "Message Format"), so that of two from one sender the
/// lower was sent first.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Sent {
    sender: String,
    serial: u32,
}

impl Sent {
    fn of(m: &zbus::Message) -> Option<Sent> {
        Some(Sent {
            sender: m.header().sender()?.to_string(),
            serial: m.primary_header().serial_num().get(),
        })
    }

    /// Whether this was sent before `other`, by the same sender. The
    /// serial wraps after 2^32 messages; a difference read as signed is
    /// right across the wrap.
    fn before(&self, other: &Sent) -> bool {
        self.sender == other.sender && (other.serial.wrapping_sub(self.serial) as i32) > 0
    }
}

/// The bus's own name, which answers for it as a sender: an error the bus
/// sends in BlueZ's place is no answer of BlueZ's.
const BUS_NAME: &str = "org.freedesktop.DBus";

struct Bus {
    conn: Connection,
    /// For Connect alone, whose wait is its own ([`CONNECT_WAIT`]).
    connecting: Connection,
    /// 1 logs the steps and the nodes; 2 every device heard too.
    verbose: u8,
    signals: Receiver<Signal>,
    /// BlueZ's answer to the last call, a value or an error: a signal
    /// BlueZ sent before it tells of a time before that call.
    answered: std::cell::RefCell<Option<Sent>>,
}

impl Bus {
    fn say(&self, level: u8, s: impl FnOnce() -> String) {
        if self.verbose >= level {
            eprintln!("bluez: {}", s());
        }
    }

    fn call<B>(
        &self,
        path: &str,
        iface: &str,
        method: &str,
        body: &B,
        shown: &str,
    ) -> Result<zbus::Message>
    where
        B: serde::ser::Serialize + zbus::zvariant::DynamicType,
    {
        self.call_on(&self.conn, path, iface, method, body, shown)
    }

    fn call_on<B>(
        &self,
        conn: &Connection,
        path: &str,
        iface: &str,
        method: &str,
        body: &B,
        shown: &str,
    ) -> Result<zbus::Message>
    where
        B: serde::ser::Serialize + zbus::zvariant::DynamicType,
    {
        self.say(1, || format!("call {iface}.{method}({shown}) on {path}"));
        let r = conn.call_method(Some(BLUEZ), path, Some(iface), method, body);
        if let Ok(m) | Err(zbus::Error::MethodError(_, _, m)) = &r {
            if let Some(sent) = Sent::of(m).filter(|s| s.sender != BUS_NAME) {
                *self.answered.borrow_mut() = Some(sent);
            }
        }
        match r {
            Ok(m) => Ok(m),
            Err(e) => {
                self.say(1, || {
                    format!("error from {iface}.{method}: {}", verbatim(&e))
                });
                Err(error_of(&e))
            }
        }
    }

    fn objects(&self) -> Result<Objects> {
        let m = self.call("/", OBJECTS, "GetManagedObjects", &(), "")?;
        m.body()
            .deserialize()
            .map_err(|e| Error::Transport(e.to_string()))
    }

    fn properties(&self, path: &str, iface: &str) -> Result<Props> {
        let m = self.call(path, PROPERTIES, "GetAll", &(iface,), iface)?;
        m.body()
            .deserialize()
            .map_err(|e| Error::Transport(e.to_string()))
    }

    /// The next signal, until `deadline`.
    fn next(&self, deadline: Instant) -> Option<Signal> {
        let left = deadline.saturating_duration_since(Instant::now());
        self.signals.recv_timeout(left).ok()
    }

    fn remove(&self, adapter: &str, device: &str) -> Result<()> {
        let path = OwnedObjectPath::try_from(device.to_string())
            .map_err(|e| Error::Transport(e.to_string()))?;
        self.call(adapter, ADAPTER, "RemoveDevice", &(path,), device)
            .map(|_| ())
    }
}

/// D-Bus's error, as BlueZ wrote it.
fn verbatim(e: &zbus::Error) -> String {
    match e {
        zbus::Error::MethodError(name, text, _) => {
            format!("{} {}", name.as_str(), text.as_deref().unwrap_or(""))
        }
        e => e.to_string(),
    }
}

/// The ATT error in BlueZ's answer to a read or a write, where it says
/// one (its `src/gatt-client.c`, `create_gatt_dbus_error`): most codes in
/// its text, and some by words of their own.
fn error_of(e: &zbus::Error) -> Error {
    match e {
        zbus::Error::MethodError(name, text, _) => {
            let text = text.as_deref().unwrap_or("");
            if let Some(code) = text
                .split_once("ATT error: 0x")
                .and_then(|(_, h)| u8::from_str_radix(h.get(..2)?, 16).ok())
            {
                return Error::Att(code);
            }
            // BlueZ says "Not paired" for insufficient authentication and
            // for the encryption errors alike.
            if text == "Not paired" {
                return Error::Att(bark_link::att::INSUFFICIENT_AUTHENTICATION);
            }
            if text == "Invalid Length" {
                return Error::Att(bark_link::att::INVALID_LENGTH);
            }
            if name.as_str() == "org.bluez.Error.NotConnected" || text == "Not connected" {
                return Error::Ended;
            }
            if matches!(
                name.as_str(),
                "org.bluez.Error.AuthenticationFailed" | "org.bluez.Error.AuthenticationRejected"
            ) {
                return Error::Authentication;
            }
            Error::Transport(verbatim(e))
        }
        zbus::Error::InputOutput(io) if io.kind() == std::io::ErrorKind::TimedOut => {
            Error::TimedOut(verbatim(e))
        }
        e => Error::Transport(verbatim(e)),
    }
}

/// The property `key` as a `T`, if it is there and is one.
fn prop<T: TryFrom<OwnedValue>>(p: &Props, key: &str) -> Option<T> {
    p.get(key)?.try_clone().ok()?.try_into().ok()
}

fn string(p: &Props, key: &str) -> Option<String> {
    prop(p, key)
}

fn strings(p: &Props, key: &str) -> Vec<String> {
    p.get(key)
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| Vec::<String>::try_from(v).ok())
        .unwrap_or_default()
}

fn boolean(p: &Props, key: &str) -> Option<bool> {
    prop(p, key)
}

fn int16(p: &Props, key: &str) -> Option<i16> {
    prop(p, key)
}

fn uint16(p: &Props, key: &str) -> Option<u16> {
    prop(p, key)
}

fn path_of(p: &Props, key: &str) -> Option<OwnedObjectPath> {
    prop(p, key)
}

fn bytes(p: &Props, key: &str) -> Option<Vec<u8>> {
    prop(p, key)
}

/// A device as the scan has it so far.
#[derive(Default)]
struct Device {
    address: String,
    name: Option<String>,
    rssi: Option<i16>,
    uuids: Vec<String>,
    paired: bool,
    /// Heard since the scan began, not only known from before.
    heard: bool,
}

impl Device {
    /// A device BlueZ held as the scan began: heard if it holds an RSSI.
    fn known(p: &Props) -> Device {
        let mut d = Device::default();
        d.update(p);
        d.heard = d.rssi.is_some();
        d
    }

    fn update(&mut self, p: &Props) {
        if let Some(a) = string(p, "Address") {
            self.address = a;
        }
        if let Some(n) = string(p, "Name") {
            self.name = Some(n);
        }
        if let Some(r) = int16(p, "RSSI") {
            self.rssi = Some(self.rssi.map_or(r, |was| was.max(r)));
        }
        if let Some(b) = boolean(p, "Paired") {
            self.paired = b;
        }
        for u in strings(p, "UUIDs") {
            if !self.uuids.contains(&u) {
                self.uuids.push(u);
            }
        }
    }

    /// The node it is, if it is one: named as a node.
    fn found(&self) -> Option<Found> {
        Some(Found {
            id: id_of_name(self.name.as_deref()?)?,
            address: self.address.clone(),
            rssi: self.rssi,
            public: self.reach(),
            bonded: self.paired,
        })
    }

    /// Public or private, by its UUIDs. BlueZ keeps every UUID a device was
    /// ever seen with, adds the services it finds on a link, and tells of
    /// no UUID seen again, so the UUIDs cannot say what changed since.
    fn reach(&self) -> Reach {
        let has = |u| self.uuids.contains(&uuid_text(u));
        Reach::of_uuids(
            has(bark_link::uuid::PUBLIC_NODE),
            has(bark_link::uuid::SERVICE),
        )
    }
}

pub struct Bluez {
    bus: Rc<Bus>,
    adapter: String,
}

impl Bluez {
    /// On the system bus, with the adapter named `adapter`, such as
    /// `hci0`, or else the first BlueZ lists; `verbose` as [`Bus`] says.
    pub fn new(adapter: Option<&str>, verbose: u8) -> Result<Bluez> {
        let bus_with = |timeout| {
            zbus::blocking::connection::Builder::system()
                .and_then(|b| b.method_timeout(timeout).build())
                .map_err(|e| Error::Transport(format!("the system D-Bus: {e}")))
        };
        let conn = bus_with(CALL_TIMEOUT)?;
        let connecting = bus_with(CONNECT_WAIT)?;
        let (tx, rx) = mpsc::channel();
        listen(&conn, tx)?;
        let bus = Rc::new(Bus {
            conn,
            connecting,
            verbose,
            signals: rx,
            answered: Default::default(),
        });
        let mut adapters: Vec<(String, Props)> = bus
            .objects()?
            .into_iter()
            .filter_map(|(path, mut i)| Some((path.to_string(), i.remove(ADAPTER)?)))
            .collect();
        adapters.sort_by(|a, b| a.0.cmp(&b.0));
        bus.say(1, || {
            let names: Vec<&str> = adapters.iter().map(|a| a.0.as_str()).collect();
            format!("adapters {names:?}")
        });
        let (path, props) = adapters
            .into_iter()
            .find(|(p, _)| adapter.is_none_or(|a| p.rsplit('/').next() == Some(a)))
            .ok_or_else(|| {
                Error::Other(match adapter {
                    Some(a) => format!("no Bluetooth adapter {a}"),
                    None => "no Bluetooth adapter".into(),
                })
            })?;
        bus.say(1, || {
            format!(
                "adapter {path}: address {:?}, powered {:?}, discovering {:?}",
                string(&props, "Address"),
                boolean(&props, "Powered"),
                boolean(&props, "Discovering")
            )
        });
        if boolean(&props, "Powered") != Some(true) {
            return Err(Error::Other(format!(
                "Bluetooth is off on {path}: turn it on (bluetoothctl power on)"
            )));
        }
        Ok(Bluez { bus, adapter: path })
    }

    fn mine(&self, path: &str) -> bool {
        path.starts_with(&format!("{}/", self.adapter))
    }

    /// The device object BlueZ holds for `address`, with its properties.
    fn device(&self, address: &str) -> Result<Option<(String, Props)>> {
        Ok(self.bus.objects()?.into_iter().find_map(|(path, mut i)| {
            let p = i.remove(DEVICE)?;
            (self.mine(path.as_str()) && string(&p, "Address").as_deref() == Some(address))
                .then(|| (path.to_string(), p))
        }))
    }

    /// A device's properties reported in a scan; an RSSI among them is
    /// the device heard.
    fn seen(
        &self,
        devices: &mut HashMap<OwnedObjectPath, Device>,
        path: OwnedObjectPath,
        p: &Props,
    ) {
        if !self.mine(path.as_str()) {
            return;
        }
        let d = devices.entry(path.clone()).or_default();
        d.update(p);
        if p.contains_key("RSSI") {
            d.heard = true;
        }
        let level = if d.found().is_some() { 1 } else { 2 };
        self.bus
            .say(level, || format!("device {path}: {}", shown(p)));
    }

    fn stop_discovery(&self) {
        // Errors are logged; the scan has what it heard either way.
        let _ = self
            .bus
            .call(&self.adapter, ADAPTER, "StopDiscovery", &(), "");
    }

    /// Stops an attempt to connect that is still under way: BlueZ's
    /// Disconnect drops a connection it is making, and answers the
    /// attempt's Connect with `br-connection-canceled`. The device stays,
    /// so the next try needs no scan.
    fn cancel(&self, device: &str) {
        let _ = self.bus.call(device, DEVICE, "Disconnect", &(), "");
    }

    /// Logs a change of the device's link, with the seconds since `start`.
    fn progress(&self, device: &str, start: Instant, s: Signal) -> Option<Props> {
        let Signal::Changed(path, iface, p, _) = s else {
            return None;
        };
        if path.as_str() != device || iface != DEVICE {
            return None;
        }
        let link: Vec<String> = ["Connected", "ServicesResolved"]
            .iter()
            .filter_map(|k| Some(format!("{k}={}", boolean(&p, k)?)))
            .collect();
        if !link.is_empty() {
            self.bus.say(1, || {
                format!(
                    "after {:.1} s: {}",
                    start.elapsed().as_secs_f64(),
                    link.join(", ")
                )
            });
        }
        Some(p)
    }

    /// Waits until the device's services are resolved, which BlueZ says
    /// once it has discovered the attribute table.
    fn resolved(&self, device: &str, start: Instant) -> Result<()> {
        let p = self.bus.properties(device, DEVICE)?;
        if boolean(&p, "ServicesResolved") == Some(true) {
            return Ok(());
        }
        let deadline = Instant::now() + RESOLVE_WAIT;
        while let Some(s) = self.bus.next(deadline) {
            let Some(p) = self.progress(device, start, s) else {
                continue;
            };
            if boolean(&p, "Connected") == Some(false) {
                return Err(Error::Ended);
            }
            if boolean(&p, "ServicesResolved") == Some(true) {
                return Ok(());
            }
        }
        Err(Error::TimedOut(format!(
            "the node's services were not found within {} s",
            RESOLVE_WAIT.as_secs()
        )))
    }

    /// Connects by the device's own method, logging the link's changes
    /// while BlueZ makes it; on no answer within [`CONNECT_WAIT`], stops
    /// the attempt.
    fn link_up(&self, device: &str, start: Instant) -> Result<()> {
        self.bus
            .say(1, || format!("call {DEVICE}.Connect() on {device}"));
        let (tx, rx) = mpsc::channel();
        let conn = self.bus.connecting.clone();
        let path = device.to_string();
        std::thread::spawn(move || {
            let r = conn.call_method(Some(BLUEZ), path.as_str(), Some(DEVICE), "Connect", &());
            let _ = tx.send(r.map(|_| ()));
        });
        loop {
            while let Some(s) = self.bus.next(Instant::now()) {
                self.progress(device, start, s);
            }
            match rx.recv_timeout(SCAN_TICK) {
                Ok(Ok(())) => {
                    self.bus.say(1, || {
                        format!(
                            "Connect answered after {:.1} s",
                            start.elapsed().as_secs_f64()
                        )
                    });
                    return Ok(());
                }
                Ok(Err(e)) => {
                    self.bus.say(1, || {
                        format!(
                            "error from {DEVICE}.Connect after {:.1} s: {}",
                            start.elapsed().as_secs_f64(),
                            verbatim(&e)
                        )
                    });
                    return Err(match error_of(&e) {
                        Error::TimedOut(_) => {
                            self.cancel(device);
                            Error::TimedOut(format!(
                                "no connection within {} s",
                                CONNECT_WAIT.as_secs()
                            ))
                        }
                        e => e,
                    });
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(Error::Transport("the Connect call was lost".into()))
                }
            }
        }
    }

    /// The link to `device`, up and its table read.
    fn open(&self, device: &str, address: &str) -> Result<BluezLink> {
        let start = Instant::now();
        self.link_up(device, start)?;
        self.resolved(device, start)?;
        let device = device.to_string();
        let mut chars = HashMap::new();
        let mut service = None;
        let objects = self.bus.objects()?;
        for (path, i) in &objects {
            if let Some(p) = i.get(SERVICE) {
                if path.as_str().starts_with(&format!("{device}/")) {
                    self.bus
                        .say(1, || format!("service {path}: {:?}", string(p, "UUID")));
                    if string(p, "UUID") == Some(uuid_text(bark_link::uuid::SERVICE)) {
                        service = Some(path.clone());
                    }
                }
            }
        }
        let service =
            service.ok_or_else(|| Error::Other(format!("{address} offers no bark service")))?;
        let mut mtu = None;
        for (path, i) in &objects {
            let Some(p) = i.get(CHARACTERISTIC) else {
                continue;
            };
            if path_of(p, "Service").as_ref() != Some(&service) {
                continue;
            }
            let uuid = string(p, "UUID").unwrap_or_default();
            if let Some(c) = Char::ALL.into_iter().find(|c| uuid_text(c.uuid()) == uuid) {
                chars.insert(c, path.to_string());
                mtu = mtu.or(uint16(p, "MTU"));
            }
        }
        self.bus.say(1, || {
            format!(
                "{} of {} characteristics found; MTU {mtu:?}",
                chars.len(),
                Char::ALL.len()
            )
        });
        Ok(BluezLink {
            bus: self.bus.clone(),
            device,
            chars,
            closed: false,
            // BlueZ exchanges the MTU itself as the link comes up, asking
            // for its most, which the node meets with the 247 it offers
            // (spec "Phone link", The service). Before BlueZ said it, the
            // default.
            mtu: mtu.unwrap_or(bark_link::DEFAULT_ATT_MTU),
        })
    }
}

/// Forwards BlueZ's signals to `tx`, from threads of their own.
fn listen(conn: &Connection, tx: mpsc::Sender<Signal>) -> Result<()> {
    let fail = |e: zbus::Error| Error::Transport(format!("subscribing to BlueZ's signals: {e}"));
    let added = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface(OBJECTS)
        .and_then(|b| b.member("InterfacesAdded"))
        .map_err(fail)?
        .build();
    let changed = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface(PROPERTIES)
        .and_then(|b| b.member("PropertiesChanged"))
        .and_then(|b| b.path_namespace("/org/bluez"))
        .map_err(fail)?
        .build();
    for rule in [added, changed] {
        let it = MessageIterator::for_match_rule(rule, conn, Some(1024)).map_err(fail)?;
        let tx = tx.clone();
        std::thread::spawn(move || {
            for m in it.flatten() {
                let h = m.header();
                let Some(member) = h.member() else { continue };
                let signal = match member.as_str() {
                    "InterfacesAdded" => m
                        .body()
                        .deserialize::<(OwnedObjectPath, Interfaces)>()
                        .ok()
                        .map(|(p, i)| Signal::Added(p, i)),
                    _ => {
                        let path = h.path().map(|p| OwnedObjectPath::from(p.to_owned()));
                        match (path, m.body().deserialize::<(String, Props, Vec<String>)>()) {
                            (Some(p), Ok((iface, props, _))) => {
                                Some(Signal::Changed(p, iface, props, Sent::of(&m)))
                            }
                            _ => None,
                        }
                    }
                };
                if let Some(s) = signal {
                    if tx.send(s).is_err() {
                        return;
                    }
                }
            }
        });
    }
    Ok(())
}

/// Properties as the log shows them.
fn shown(p: &Props) -> String {
    let mut keys: Vec<_> = p.iter().collect();
    keys.sort_by(|a, b| a.0.cmp(b.0));
    keys.iter()
        .map(|(k, v)| format!("{k}={v:?}"))
        .collect::<Vec<_>>()
        .join(", ")
}

impl Transport for Bluez {
    type Link = BluezLink;

    fn scan(
        &mut self,
        time: Duration,
        enough: &mut dyn FnMut(&[Found], Duration) -> bool,
    ) -> Result<Vec<Found>> {
        // LE alone, and only what advertises the service or the public
        // node's UUID, as the app scans (spec "Phone link", Finding the
        // node); every advertisement, so that RSSI is the latest.
        let uuids = vec![
            uuid_text(bark_link::uuid::SERVICE),
            uuid_text(bark_link::uuid::PUBLIC_NODE),
        ];
        let mut filter: HashMap<&str, Value> = HashMap::new();
        filter.insert("Transport", Value::from("le"));
        filter.insert("UUIDs", Value::from(uuids.clone()));
        filter.insert("DuplicateData", Value::from(true));
        let shown_filter = format!("Transport=le, UUIDs={uuids:?}, DuplicateData=true");
        self.bus.call(
            &self.adapter,
            ADAPTER,
            "SetDiscoveryFilter",
            &(filter,),
            &shown_filter,
        )?;
        // A device BlueZ holds with an RSSI was heard in a discovery that
        // runs now, another program's perhaps: BlueZ clears the RSSI when
        // the last discovery stops. While one runs, the controller reports
        // an advertiser only now and then, so such a device counts as
        // heard; and the device is kept, as one removed is reported again
        // only when the controller next reports it.
        let mut devices: HashMap<OwnedObjectPath, Device> = HashMap::new();
        for (path, mut i) in self.bus.objects()? {
            let Some(p) = i.remove(DEVICE) else { continue };
            if self.mine(path.as_str()) {
                devices.insert(path, Device::known(&p));
            }
        }
        for d in devices.values().filter(|d| d.heard) {
            if let Some(f) = d.found() {
                self.bus.say(1, || {
                    format!(
                        "{} heard before this scan, at {:?} dBm",
                        crate::link::id_text(f.id),
                        f.rssi
                    )
                });
            }
        }
        self.bus
            .call(&self.adapter, ADAPTER, "StartDiscovery", &(), "")?;
        let start = Instant::now();
        let deadline = start + time;
        let heard = |devices: &HashMap<OwnedObjectPath, Device>| -> Vec<Found> {
            let mut f: Vec<Found> = devices
                .values()
                .filter(|d| d.heard)
                .filter_map(Device::found)
                .collect();
            f.sort_by(|a, b| a.address.cmp(&b.address));
            f
        };
        let mut done = enough(&heard(&devices), Duration::ZERO);
        while !done && Instant::now() < deadline {
            let tick = deadline.min(Instant::now() + SCAN_TICK);
            match self.bus.next(tick) {
                Some(Signal::Added(path, mut i)) => {
                    if let Some(p) = i.remove(DEVICE) {
                        self.seen(&mut devices, path, &p);
                    }
                }
                Some(Signal::Changed(path, iface, p, _)) if iface == DEVICE => {
                    self.seen(&mut devices, path, &p);
                }
                Some(Signal::Changed(path, iface, p, _))
                    if iface == ADAPTER && path.as_str() == self.adapter =>
                {
                    self.bus.say(1, || format!("adapter changed {}", shown(&p)));
                }
                _ => {}
            }
            done = enough(&heard(&devices), start.elapsed());
        }
        // What BlueZ holds now: a device heard at the same RSSI as before
        // sends no change, but its RSSI is set while discovery runs.
        if !done {
            for (path, mut i) in self.bus.objects()? {
                if let (Some(p), Some(d)) = (i.remove(DEVICE), devices.get_mut(&path)) {
                    if int16(&p, "RSSI").is_some() {
                        d.update(&p);
                        d.heard = true;
                    }
                }
            }
        }
        self.stop_discovery();
        let others = devices
            .values()
            .filter(|d| d.heard && d.found().is_none())
            .count();
        self.bus.say(1, || {
            format!("{others} other devices heard (-vv lists them)")
        });
        Ok(heard(&devices))
    }

    fn connect(&mut self, node: &Found) -> Result<BluezLink> {
        let (device, before) = self.device(&node.address)?.ok_or(Error::NoDevice)?;
        self.bus
            .say(1, || format!("device {device}: {}", shown(&before)));
        let link = self.open(&device, &node.address);
        // Whatever is left of a failed attempt, a connection being made or
        // a link whose table was not read, ends, so that the next try
        // starts afresh with Connect.
        if link.is_err() {
            self.cancel(&device);
        }
        link
    }

    fn bonded(&mut self, address: &str) -> Result<bool> {
        Ok(self
            .device(address)?
            .is_some_and(|(_, p)| boolean(&p, "Paired") == Some(true)))
    }

    fn forget(&mut self, address: &str) -> Result<()> {
        match self.device(address)? {
            Some((device, _)) => self.bus.remove(&self.adapter, &device),
            None => Ok(()),
        }
    }

    /// BlueZ removes a device it holds no bond with once no discovery has
    /// heard it for a while, 30 s by its default (`TemporaryTimeout`), so
    /// a device it holds was heard lately, or is bonded.
    fn known(&mut self) -> Result<Vec<Found>> {
        let mut found = Vec::new();
        for (path, mut i) in self.bus.objects()? {
            let Some(p) = i.remove(DEVICE) else { continue };
            if !self.mine(path.as_str()) {
                continue;
            }
            if let Some(f) = Device::known(&p).found() {
                self.bus.say(1, || {
                    format!("BlueZ holds {} at {path}", crate::link::id_text(f.id))
                });
                found.push(f);
            }
        }
        Ok(found)
    }

    /// The adapter's discovery runs while this tool's does not: the tool
    /// asks this only with its own stopped.
    fn others_scanning(&mut self) -> Result<bool> {
        let p = self.bus.properties(&self.adapter, ADAPTER)?;
        Ok(boolean(&p, "Discovering") == Some(true))
    }

    fn warn(&mut self, line: &str) {
        eprintln!("bark: {line}");
    }
}

pub struct BluezLink {
    bus: Rc<Bus>,
    device: String,
    chars: HashMap<Char, String>,
    mtu: u16,
    /// Disconnected already, by [`Link::disconnect`].
    closed: bool,
}

impl BluezLink {
    fn path(&self, c: Char) -> Result<&str> {
        self.chars
            .get(&c)
            .map(String::as_str)
            .ok_or_else(|| Error::Other(format!("the node has no {c:?} characteristic")))
    }

    /// WriteValue of `kind`: `request`, which the node answers, or
    /// `command`, a write without response. BlueZ writes a value longer
    /// than one PDU as a long write.
    fn write_as(&mut self, c: Char, value: &[u8], kind: &str) -> Result<()> {
        let path = self.path(c)?;
        let mut options: HashMap<&str, Value> = HashMap::new();
        options.insert("type", Value::from(kind));
        let shown = shown_write(c, value, kind);
        self.bus.call(
            path,
            CHARACTERISTIC,
            "WriteValue",
            &(value, options),
            &shown,
        )?;
        Ok(())
    }
}

/// A write as the log shows it. A command is shown by its length alone,
/// as an image's pieces would fill the log, and a Home write too, as it
/// holds the mailbox key.
fn shown_write(c: Char, value: &[u8], kind: &str) -> String {
    match (c, kind) {
        (Char::Home, _) | (_, "command") => format!("{c:?} {} bytes, type={kind}", value.len()),
        _ => format!("{c:?} {}, type={kind}", hex(value)),
    }
}

impl Link for BluezLink {
    fn mtu(&self) -> u16 {
        self.mtu
    }

    fn read(&mut self, c: Char) -> Result<Vec<u8>> {
        let path = self.path(c)?;
        let options: HashMap<&str, Value> = HashMap::new();
        let m = self.bus.call(
            path,
            CHARACTERISTIC,
            "ReadValue",
            &(options,),
            &format!("{c:?}"),
        )?;
        let v: Vec<u8> = m
            .body()
            .deserialize()
            .map_err(|e| Error::Transport(e.to_string()))?;
        self.bus.say(1, || format!("read {c:?}: {}", hex(&v)));
        Ok(v)
    }

    fn write(&mut self, c: Char, value: &[u8]) -> Result<()> {
        self.write_as(c, value, "request")
    }

    fn write_command(&mut self, c: Char, value: &[u8]) -> Result<()> {
        self.write_as(c, value, "command")
    }

    fn subscribe(&mut self, c: Char) -> Result<()> {
        let path = self.path(c)?;
        self.bus
            .call(path, CHARACTERISTIC, "StartNotify", &(), &format!("{c:?}"))
            .map(|_| ())
    }

    /// BlueZ tells a value as a change of the characteristic's Value
    /// property, for a notification and for the answer to a read alike,
    /// and the tool's queue holds every signal since it began: one BlueZ
    /// sent before its last answer is from before the last request.
    fn notified(&mut self, wait: Duration) -> Result<Option<(Char, Vec<u8>)>> {
        let deadline = Instant::now() + wait;
        while let Some(s) = self.bus.next(deadline) {
            let Signal::Changed(path, iface, p, sent) = s else {
                continue;
            };
            if path.as_str() == self.device
                && iface == DEVICE
                && boolean(&p, "Connected") == Some(false)
            {
                self.bus.say(1, || "the link ended".into());
                return Err(Error::Ended);
            }
            if iface != CHARACTERISTIC {
                continue;
            }
            let Some(v) = bytes(&p, "Value") else {
                continue;
            };
            if let Some((&c, _)) = self
                .chars
                .iter()
                .find(|(_, cp)| cp.as_str() == path.as_str())
            {
                let answered = self.bus.answered.borrow();
                if let (Some(sent), Some(answered)) = (&sent, answered.as_ref()) {
                    if sent.before(answered) {
                        self.bus.say(1, || {
                            format!("skipped {c:?}, sent before the last answer: {}", hex(&v))
                        });
                        continue;
                    }
                }
                self.bus.say(1, || format!("notified {c:?}: {}", hex(&v)));
                return Ok(Some((c, v)));
            }
        }
        Ok(None)
    }

    fn pair(&mut self, code: Option<u32>) -> Result<()> {
        let agent = Agent {
            code,
            verbose: self.bus.verbose,
        };
        let path = OwnedObjectPath::try_from(AGENT_PATH).expect("a valid path");
        self.bus
            .conn
            .object_server()
            .at(AGENT_PATH, agent)
            .map_err(|e| Error::Transport(format!("serving the pairing agent: {e}")))?;
        // The node shows a passkey and takes none (its DisplayOnly), and
        // this side types it, so the agent is one with a keyboard alone:
        // passkey entry (Vol 3 Part H §2.3.5.1, Table 2.8). BlueZ asks the
        // agent of the one who asks for the pairing.
        let registered = self.bus.call(
            "/org/bluez",
            AGENT_MANAGER,
            "RegisterAgent",
            &(&path, "KeyboardOnly"),
            &format!("{AGENT_PATH}, KeyboardOnly"),
        );
        let paired = registered.and_then(|_| {
            self.bus
                .call(&self.device, DEVICE, "Pair", &(), "")
                .map(|_| ())
        });
        let _ = self.bus.call(
            "/org/bluez",
            AGENT_MANAGER,
            "UnregisterAgent",
            &(&path,),
            AGENT_PATH,
        );
        let _ = self.bus.conn.object_server().remove::<Agent, _>(AGENT_PATH);
        paired?;
        let p = self.bus.properties(&self.device, DEVICE)?;
        self.bus
            .say(1, || format!("device after pairing: {}", shown(&p)));
        // A pairing that does not bond the node takes as none.
        if boolean(&p, "Bonded") == Some(false) {
            return Err(Error::Other("paired but not bonded".into()));
        }
        Ok(())
    }

    fn disconnect(mut self) -> Result<()> {
        self.close()
    }
}

/// BlueZ keeps a link up after the program that made it has gone, so a
/// link dropped on an error is ended too.
impl Drop for BluezLink {
    fn drop(&mut self) {
        if !self.closed {
            let _ = self.close();
        }
    }
}

impl BluezLink {
    fn close(&mut self) -> Result<()> {
        self.closed = true;
        self.bus
            .call(&self.device, DEVICE, "Disconnect", &(), "")
            .map(|_| ())
    }
}

/// BlueZ's answers to an agent's refusal.
#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.bluez.Error")]
enum AgentError {
    Rejected(String),
}

/// The pairing agent: answers BlueZ's request for the passkey with the
/// code given, or asks the person on the terminal, and refuses every other
/// kind of pairing, as the node offers none (spec "Phone link", Pairing).
struct Agent {
    code: Option<u32>,
    verbose: u8,
}

impl Agent {
    fn say(&self, s: &str) {
        if self.verbose >= 1 {
            eprintln!("agent: {s}");
        }
    }
}

#[zbus::interface(name = "org.bluez.Agent1")]
impl Agent {
    fn release(&self) {
        self.say("Release");
    }

    async fn request_passkey(
        &self,
        device: OwnedObjectPath,
    ) -> std::result::Result<u32, AgentError> {
        self.say(&format!("RequestPasskey {device}"));
        let code = match self.code {
            Some(c) => Some(c),
            None => {
                blocking::unblock(|| {
                    eprint!("The code on the node's screen: ");
                    let mut line = String::new();
                    std::io::stdin().lock().read_line(&mut line).ok()?;
                    line.trim().parse::<u32>().ok()
                })
                .await
            }
        };
        match code {
            Some(c) if c < bark_link::phones::CODES => {
                self.say(&format!("answering passkey {c:06}"));
                Ok(c)
            }
            _ => Err(AgentError::Rejected("not a six-digit code".into())),
        }
    }

    fn request_pin_code(&self, device: OwnedObjectPath) -> std::result::Result<String, AgentError> {
        self.say(&format!("RequestPinCode {device}: refused"));
        Err(AgentError::Rejected("the node pairs by passkey".into()))
    }

    fn display_pin_code(
        &self,
        device: OwnedObjectPath,
        pincode: String,
    ) -> std::result::Result<(), AgentError> {
        self.say(&format!("DisplayPinCode {device} {pincode}: refused"));
        Err(AgentError::Rejected("the node pairs by passkey".into()))
    }

    fn display_passkey(&self, device: OwnedObjectPath, passkey: u32, entered: u16) {
        self.say(&format!(
            "DisplayPasskey {device} {passkey:06} entered {entered}"
        ));
    }

    fn request_confirmation(
        &self,
        device: OwnedObjectPath,
        passkey: u32,
    ) -> std::result::Result<(), AgentError> {
        self.say(&format!(
            "RequestConfirmation {device} {passkey:06}: refused"
        ));
        Err(AgentError::Rejected(
            "the node pairs by passkey entry".into(),
        ))
    }

    fn request_authorization(
        &self,
        device: OwnedObjectPath,
    ) -> std::result::Result<(), AgentError> {
        self.say(&format!("RequestAuthorization {device}: refused"));
        Err(AgentError::Rejected("the node pairs by passkey".into()))
    }

    fn authorize_service(
        &self,
        device: OwnedObjectPath,
        uuid: String,
    ) -> std::result::Result<(), AgentError> {
        self.say(&format!("AuthorizeService {device} {uuid}: refused"));
        Err(AgentError::Rejected("no service is offered".into()))
    }

    fn cancel(&self) {
        self.say("Cancel: BlueZ ended the request");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(kv: &[(&str, Value<'_>)]) -> Props {
        kv.iter()
            .map(|(k, v)| {
                (
                    k.to_string(),
                    OwnedValue::try_from(v.try_clone().unwrap()).unwrap(),
                )
            })
            .collect()
    }

    /// Seen public, linked, made private: BlueZ keeps the public node's
    /// UUID and adds the service's, so the scan cannot tell, and says so
    /// rather than an answer that may be stale.
    #[test]
    fn a_node_linked_once_is_not_called_public_or_private() {
        let mut d = Device::default();
        d.update(&props(&[
            ("Address", Value::from("E2:49:1C:03:EF:88")),
            ("Name", Value::from("bark-bae6e6cbf4f5")),
            ("RSSI", Value::from(-53i16)),
            (
                "UUIDs",
                Value::from(vec![uuid_text(bark_link::uuid::PUBLIC_NODE)]),
            ),
        ]));
        assert_eq!(d.found().unwrap().public, Reach::Public);
        d.update(&props(&[(
            "UUIDs",
            Value::from(vec![
                uuid_text(bark_link::uuid::PUBLIC_NODE),
                uuid_text(bark_link::uuid::SERVICE),
            ]),
        )]));
        let f = d.found().unwrap();
        assert_eq!(f.public, Reach::Unknown);
        assert_eq!(crate::link::id_text(f.id), "bae6e6cbf4f5");
    }

    #[test]
    fn a_private_node_advertises_the_service_alone() {
        let mut d = Device::default();
        d.update(&props(&[
            ("Name", Value::from("bark-bae6e6cbf4f5")),
            (
                "UUIDs",
                Value::from(vec![uuid_text(bark_link::uuid::SERVICE)]),
            ),
        ]));
        assert_eq!(d.found().unwrap().public, Reach::Private);
    }

    /// Of one sender's messages the lower serial came first, across the
    /// serial's wrap too; another sender's are not ordered.
    #[test]
    fn a_serial_orders_one_senders_messages() {
        let sent = |sender: &str, serial| Sent {
            sender: sender.into(),
            serial,
        };
        assert!(sent(":1.5", 7).before(&sent(":1.5", 8)));
        assert!(!sent(":1.5", 8).before(&sent(":1.5", 8)));
        assert!(!sent(":1.5", 9).before(&sent(":1.5", 8)));
        assert!(sent(":1.5", u32::MAX).before(&sent(":1.5", 1)));
        assert!(!sent(":1.5", 7).before(&sent(":1.6", 8)));
    }

    /// The log never shows the mailbox key a Home write holds.
    #[test]
    fn a_home_write_is_logged_by_its_length() {
        let key = [0xab; 32];
        let mut v = vec![1];
        v.extend_from_slice(&key);
        v.extend_from_slice(&[0, 0, 0, 9]);
        let shown = shown_write(Char::Home, &v, "request");
        assert_eq!(shown, "Home 37 bytes, type=request");
        assert_eq!(
            shown_write(Char::Clock, &[1, 2], "request"),
            "Clock 0102, type=request"
        );
    }

    /// While a discovery runs, BlueZ holds the RSSI of a device heard in
    /// it, and the controller may not report the device again soon.
    #[test]
    fn a_device_holding_an_rssi_counts_as_heard() {
        let name = ("Name", Value::from("bark-bae6e6cbf4f5"));
        let d = Device::known(&props(&[name.clone(), ("RSSI", Value::from(-50i16))]));
        assert!(d.heard);
        assert_eq!(d.found().unwrap().rssi, Some(-50));
        assert!(!Device::known(&props(&[name])).heard);
    }
}
