//! What the driver tells the core and what the core asks the driver to do;
//! the contract is `docs/core-interface.md`. In short: the radio listens on
//! the channel of the last [`Action::Listen`]; `Lbt`, `Rssi`, `Transmit` and `Serve`
//! are excursions, at most one outstanding, each reported by exactly one
//! completion event, after which the radio listens again.

use crate::ids::{MsgId, NodeId};
use crate::position::Position;
use crate::radio::Channel;
use crate::status::Status;
use crate::store::Stored;
use crate::time::{Duration, Instant};
use crate::update::{Image, Piece};

/// Largest LoRa payload the SX126x carries, and so the largest frame the
/// core emits or accepts.
pub const MAX_FRAME: usize = 255;

/// A frame to transmit. Fixed-size so that no action allocates.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Frame {
    /// Channel to transmit on.
    pub channel: Channel,
    /// Preamble symbols; never below `radio::MIN_PREAMBLE_SYMBOLS`.
    pub preamble_symbols: u16,
    /// Number of valid bytes in `bytes`.
    pub len: u8,
    /// Payload bytes; only `..len` are meaningful.
    pub bytes: [u8; MAX_FRAME],
}

impl Frame {
    /// The valid bytes.
    pub fn payload(&self) -> &[u8] {
        &self.bytes[..self.len as usize]
    }
}

impl core::fmt::Debug for Frame {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Frame")
            .field("channel", &self.channel)
            .field("preamble_symbols", &self.preamble_symbols)
            .field("bytes", &self.payload())
            .finish()
    }
}

/// Something that happened, delivered to the core with the time it is
/// delivered at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event<'a> {
    /// The driver's clock reached the core's `next_wakeup()`.
    Wakeup,
    /// A frame with a valid CRC was received while listening on `channel`.
    Received {
        /// Channel the radio was listening on.
        channel: Channel,
        /// Packet RSSI in dBm as the radio reports it.
        rssi_dbm: i16,
        /// Packet SNR in dB as the radio reports it.
        snr_db: i8,
        /// The LoRa payload.
        bytes: &'a [u8],
    },
    /// Completion of [`Action::Lbt`].
    LbtDone {
        /// Channel that was checked.
        channel: Channel,
        /// Whether the channel activity detection saw a LoRa preamble.
        busy: bool,
        /// The instantaneous RSSI in dBm read while it sampled, as read; on
        /// a radio whose reading there does not agree with one taken while
        /// listening, read in receive after it (`docs/core-interface.md`,
        /// "Radio", rule 5).
        dbm: i16,
    },
    /// Completion of [`Action::Rssi`].
    RssiSample {
        /// Channel that was sampled.
        channel: Channel,
        /// Instantaneous RSSI in dBm.
        dbm: i16,
    },
    /// Completion of [`Action::Transmit`]: the frame has left the antenna.
    TxDone,
    /// A command from the application.
    App(AppCommand<'a>),
    /// The board tells of itself.
    Platform(Platform),
    /// The driver's store of the update's images tells or asks.
    UpdateStore(UpdateStore),
}

impl<'a> From<AppCommand<'a>> for Event<'a> {
    fn from(cmd: AppCommand<'a>) -> Self {
        Event::App(cmd)
    }
}

impl From<Platform> for Event<'_> {
    fn from(told: Platform) -> Self {
        Event::Platform(told)
    }
}

impl From<UpdateStore> for Event<'_> {
    fn from(told: UpdateStore) -> Self {
        Event::UpdateStore(told)
    }
}

/// Commands from the application: a person's phone, the mailbox, a serial
/// console, or the simulator's traffic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppCommand<'a> {
    /// Originate a message to `(dst_pos, dst_id)`, whose ID is
    /// [`MsgId::of`] the three. Offer it only while
    /// [`crate::Core::accepts_send`] holds; nothing is reported back but
    /// [`AppEvent::GivenBack`] and, if its notify bit is set,
    /// [`AppEvent::Notice`].
    Send {
        /// The destination's position (spec "Addresses").
        dst_pos: Position,
        /// The destination node.
        dst_id: NodeId,
        /// Opaque payload; the core never looks inside.
        payload: &'a [u8],
        /// The notify bit (spec "Notices"): the application gives it, and
        /// the core carries it in every DATA of the message as given,
        /// never setting it itself.
        notify: bool,
        /// Which of the application's senders it is from, a phone or the
        /// mailbox: opaque to the core, which keeps it with the message
        /// and hands it back in [`AppEvent::GivenBack`] (spec "Sending").
        tag: u8,
    },
    /// A map point set in the app, which wins over GPS (spec "Position").
    SetPosition {
        /// New position.
        position: Position,
    },
    /// Clear the map point (spec "Position"); the driver hands fixes again.
    ClearMapPoint,
    /// Ask a neighbour for its status (spec "Neighbour status"). An answer,
    /// if one comes, is [`AppEvent::Status`]; an unknown node is not asked.
    Ask {
        /// The neighbour.
        neighbour: NodeId,
    },
    /// Ask who is in reach: begin a burst, which the relays in reach
    /// answer, unless one runs; refused, [`AppEvent::ScanRefused`], when
    /// the node has no place, its bucket cannot pay for a burst now, or it
    /// flushes to turn sleepy (spec "Heartbeat", "The neighbour map").
    Scan,
    /// Whether the application takes the messages that come for this
    /// node; it does from the start. While it does not, the node refuses
    /// every DATA whose `dst_id` is its own and gives back, no way, the
    /// application's own message for itself; what the inbox holds stays
    /// (spec "Receiving DATA", An application that takes no messages).
    TakesMessages(bool),
}

/// What the board tells of itself: its power, its battery, its GPS and its
/// button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    /// A GPS fix that passed the driver's plausibility checks (spec
    /// "Position"); the core decides whether it takes it as its position.
    Fix {
        /// Where the fix puts the node.
        position: Position,
    },
    /// The receiver's latest reading, about once a second while it runs:
    /// the mean C/N0, dB-Hz, of the satellites it used, whether or not
    /// its fix is handed, 0 when it used none. None comes while it rests:
    /// the core keeps the last, with its age (spec "Neighbour status").
    Signal {
        /// The mean C/N0, dB-Hz.
        cn0: u8,
    },
    /// The GPS runs but gives no fix the driver hands: the receiver lost
    /// its fix, or the driver dropped one. Sent at the change from fixes
    /// to none, so the gap does not count toward a run of far fixes.
    NoFix,
    /// Whether external power, USB, is present: at boot and at every
    /// change (spec "Nodes").
    Power {
        /// External power is present.
        external: bool,
    },
    /// A person holds the board's button: the node flips its role until
    /// the next change of external power (spec "Nodes"). A flip, not a
    /// target, since the button is one input and the core knows the role.
    ForceRole,
    /// What the battery read, on battery once a minute while the radio
    /// does not transmit, as the driver works it out of the board's
    /// reading (spec "Sleepy nodes").
    Battery {
        /// The charge left, as the node's status tells it
        /// (spec "Neighbour status").
        level: crate::status::Battery,
        /// At or below the level at which a fixed relay on battery turns
        /// sleepy, and not at or above the level at which it relays
        /// again since.
        low: bool,
    },
}

/// What the driver's store of the update's images tells and asks (spec
/// "Updates over the mesh").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateStore {
    /// The image this node holds whole and has checked, the one it runs
    /// or one staged after its signature passed: at boot and after each
    /// change (spec "Updates over the mesh").
    Holds(Image),
    /// Block 0 of `image`, the one sought ([`Action::Seek`]), decoded
    /// from the pieces handed and was checked: `ok` if it proves the image,
    /// which the driver then keeps until its store begins it or another
    /// image is sought; else its pieces are dropped and the seek ends. Said
    /// for every block 0 whose pieces are in, at once: the check waits on
    /// nothing.
    Proof {
        /// The image sought.
        image: Image,
        /// It proves the image.
        ok: bool,
    },
    /// The store gathers `image`, having begun with its table, block 0,
    /// which proved it: in answer to [`Action::Gather`] once the store has
    /// begun it, or resumed it if it kept it, and at boot, unasked, for a
    /// gather the store kept and proved again, unless the core asked for
    /// one first.
    Gather {
        /// The image.
        image: Image,
        /// The blocks the store holds, a bit each, block 0's among them.
        held: u64,
    },
    /// How near the driver is to rebooting into an image it staged
    /// (spec "Updates over the mesh", the install).
    Reboot(Reboot),
    /// A block, 1 or later, of the image the node gathers decoded from its
    /// stored pieces ([`Action::StorePiece`]); `ok` if it matched its
    /// entry, else the node gathers it again.
    Block {
        /// The image gathered.
        image: Image,
        /// The block.
        index: u8,
        /// It matched its entry.
        ok: bool,
    },
    /// The image the node gathers, of this version, failed its check as
    /// it was staged: the gather ends, and no image of the version counts
    /// any more. The driver keeps the version among those given up, which
    /// its policy takes no more (spec "Updates over the mesh").
    Rejected(u32),
    /// The store no longer gathers `image`: an image from a phone or over
    /// USB took its place in the staged slot. The gather ends, and the
    /// version is not given up: the image may count and be sought again
    /// (spec "Updates over the mesh"). Of another image it is stale.
    Dropped(Image),
}

/// Why a node ended a message or a notice it held (spec "Forwarding",
/// "Notices"), for logs and metrics through [`Trace::Dropped`]. Of these
/// only a message for a node dropped at its owner, [`DropReason::QueueExpired`]
/// and [`DropReason::DeliveryFull`], begins a not-there notice, where the
/// message's notify bit is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DropReason {
    /// A message with no application to go back to, handed on when its
    /// node turned sleepy, has no neighbour left to try at the node that
    /// handed it on (spec "Sleepy nodes", "Return to parent"); a notice of
    /// a message whose record holds neither a parent nor a sender (spec
    /// "Notices").
    NoRoute,
    /// Sending it on would need a count above the largest
    /// (spec "Hop count").
    HopCap,
    /// Sending it on would need a wrong-hop count above the cap
    /// ([`crate::Numbers::wrong_hop_cap`], spec "Hop count").
    WrongHopCap,
    /// No place for its record (spec "Message records"); the table
    /// outnumbers the send queue's places, so this does not happen. For a
    /// notice, no record of its message is left (spec "Notices").
    NoRecord,
    /// The send queue had no place (spec "Send queue").
    SendQueueFull,
    /// The hand-over back to the parent failed (spec "Return to parent").
    ReturnFailed,
    /// The parent answered the return seen (spec "Return to parent").
    ReturnSeen,
    /// A return to a sleepy parent found no place in the delivery queue
    /// (spec "Return to parent").
    ReturnNoPlace,
    /// A return's or a notice's sleepy parent, which needs a holder's
    /// window, is not heard here, or this node holds no mail, being sleepy
    /// or carried, or a held one's parent left the heard table (spec
    /// "Return to parent").
    ReturnUnheard,
    /// A return held for a sleepy parent gave its place in the delivery
    /// queue up to a message for a node (spec "Delivery queue").
    ReturnEvicted,
    /// A notice gave its place, in the send queue's regular room or held
    /// for a sleepy parent in the delivery queue, up to a packet that had
    /// no other (spec "Notices", Giving its place).
    NoticeGavePlace,
    /// A return or a notice held for a sleepy parent that the flush of a
    /// relay turning sleepy did not deliver (spec "Return to parent",
    /// "Sleepy nodes").
    ReturnNotFlushed,
    /// The node it is for did not take it within the delivery TTL, or by
    /// the end of its hand-over under way then (spec "Delivery queue").
    QueueExpired,
    /// The delivery queue, or for this node's application the inbox, had
    /// no room for it (spec "Delivery queue").
    DeliveryFull,
    /// The payload is longer than a DATA frame holds (spec "Packet formats").
    PayloadTooLong,
    /// The application's message, given back to it
    /// ([`AppEvent::GivenBack`], which says why).
    GivenBack,
    /// An ACK took it, and when the ACK had left, the place there had been
    /// for it was gone, for what the refusal names (spec "The ACK"). Its
    /// sender is done with it, so it ends here.
    NoPlaceLeft(Refused),
}

/// How near a driver is to rebooting into an image it staged
/// (spec "Updates over the mesh", the install).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reboot {
    /// Not about to: none is staged, or the power allows no swap.
    #[default]
    Off,
    /// About to: the node takes no message from its application, and
    /// otherwise goes on as any node while the driver waits for its
    /// phones.
    Soon,
    /// Closing: it sends nothing but its ACKs and the attempt under way,
    /// and begins no hand-over and no further attempt of one (spec
    /// "Hand-over", step 6), so that it may reset once
    /// [`crate::Node::closed`].
    Closing,
}

/// Why a node refused a DATA packet (spec "Receiving DATA"), for logs and
/// metrics through [`Trace::Refused`]. Not an end: its sender still holds
/// the message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Refused {
    /// No place for its record (spec "Message records"); the table
    /// outnumbers the send queue's places, so this does not happen.
    NoRecord,
    /// The send queue had no place (spec "Send queue").
    SendQueueFull,
    /// The duty-cycle bucket could not fit it, or the ACK that would take
    /// it (spec "Duty cycle cap").
    Budget,
    /// Every neighbour that could take it is banned
    /// (spec "Receiving DATA").
    Banned,
    /// The queue for its next hop would make it wait too long (spec
    /// "Receiving DATA", "Send queue").
    SameHop,
    /// The delivery queue, or for this node's application the inbox, had
    /// no room for it (spec "Delivery queue").
    DeliveryFull,
    /// It is for this node, whose application takes no messages
    /// (spec "Receiving DATA").
    TakesNoMessages,
    /// Received, and the ACK that takes it could not go out
    /// (spec "The ACK").
    Unanswered,
}

/// Events for the application side. Nothing else is reported of a
/// message it sent (`docs/core-interface.md`, "Application").
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppEvent {
    /// A message arrived for this node's application, and waits in the
    /// inbox until the application confirms it ([`crate::Core::inbox`],
    /// [`crate::Core::confirm`]).
    Message {
        /// Its id.
        msg_id: MsgId,
    },
    /// The application's message is the application's again, for `why`
    /// (spec "Addresses"): it may offer it again, at `retry_at` for a
    /// busy one, or give it up.
    GivenBack {
        /// Its id.
        msg_id: MsgId,
        /// The end of the wait the refusal asked for; for any other why,
        /// when it was given back.
        retry_at: Instant,
        /// Why.
        why: Why,
        /// The tag it was sent with ([`AppCommand::Send`]).
        tag: u8,
    },
    /// A notice of the application's message ended here, at its origin
    /// (spec "Notices"): at most once for each kind, never a not-there
    /// notice after an arrived one.
    Notice {
        /// The message it tells of.
        msg_id: MsgId,
        /// What it tells.
        kind: crate::wire::NoticeKind,
        /// The tag the message was sent with ([`AppCommand::Send`]).
        tag: u8,
    },
    /// The node's first rotation (spec "Channel at boot"): at boot, at
    /// each relay it learns in it, and at its end.
    Boot {
        /// The relays, nodes that are not sleepy, it knows now.
        relays: u8,
        /// When the first rotation ends; `None` once it has.
        ends: Option<Instant>,
    },
    /// The first frame of any kind from another node since boot that
    /// decoded; once a boot. An image gathered over the mesh keeps itself
    /// only once it has heard a node (spec "Updates over the mesh").
    Heard,
    /// A neighbour told its status, asked by [`AppCommand::Ask`]
    /// (spec "Neighbour status").
    Status {
        /// The neighbour.
        from: NodeId,
        /// What it says of itself.
        status: Status,
    },
    /// The node begins no burst for [`AppCommand::Scan`], and why: told
    /// in the step that handled it, so the application can answer its
    /// ask (spec "Heartbeat", "The neighbour map").
    ScanRefused(NoScan),
}

/// Why the node begins no burst for the application's scan (spec
/// "Heartbeat").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NoScan {
    /// It has no position to send, which a heartbeat carries (spec
    /// "Position").
    NoPosition,
    /// Its bucket cannot pay for a burst and keep the reply reserve.
    Airtime,
    /// It flushes to turn sleepy.
    Leaving,
}

/// Why the node gave its application's message back (spec "Addresses";
/// the codes are Given back's, spec "Sending").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Why {
    /// Refused, with a wait.
    Busy,
    /// The node has no live neighbour left.
    NoNeighbour,
    /// Its search came back with nowhere left to go.
    NoWay,
}

impl Why {
    /// Its code on the phone link.
    pub const fn code(self) -> u8 {
        match self {
            Why::Busy => 0,
            Why::NoNeighbour => 1,
            Why::NoWay => 2,
        }
    }

    /// The why of `code`, `None` for a code this build does not know.
    pub const fn from_code(code: u8) -> Option<Why> {
        match code {
            0 => Some(Why::Busy),
            1 => Some(Why::NoNeighbour),
            2 => Some(Why::NoWay),
            _ => None,
        }
    }
}

/// How a message held for a node reached it ([`Trace::Delivered`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Delivery {
    /// In the window after its beat (spec "Delivery").
    Window,
    /// Outside its window, with the long preamble (spec "Delivery").
    Long,
    /// Once, with the long preamble, from a relay that leaves to turn
    /// sleepy (spec "Delivery").
    Flush,
    /// To the node itself heard as a node that is not sleepy, with the
    /// ordinary preamble (spec "Delivery").
    Relay,
}

/// What the core asks the driver to do. `Transmit` carries a frame by
/// value, as the core allocates nothing; drivers hold one at a time.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Set the resting channel. Takes effect at once; the driver listens here
    /// whenever no excursion is in progress.
    Listen(Channel),
    /// Listen before talking on `channel`: one channel activity detection
    /// with the RSSI read while it samples; report `Event::LbtDone`.
    Lbt(Channel),
    /// Sample instantaneous RSSI on `channel`; report `Event::RssiSample`.
    Rssi(Channel),
    /// Transmit a frame; report `Event::TxDone`.
    Transmit(Frame),
    /// The radio may receive duty-cycled on the resting channel until this
    /// instant, with the periods of [`crate::sniff::periods`]. What it
    /// catches is `Event::Received` as ever. The core's next `Listen`,
    /// `Lbt`, `Rssi` or `Transmit` ends it sooner; then the radio listens
    /// on the resting channel again (`docs/core-interface.md`, "Radio",
    /// rule 10).
    Sniff(Instant),
    /// Tell the application something.
    App(AppEvent),
    /// Keep this across a reboot, in place of what was kept before, and
    /// hand it back in [`crate::NodeFacts::stored`] at the next boot. Emitted
    /// only when it changes.
    Store(Stored),
    /// Run the GPS until this instant and hand the first fix that passes
    /// the checks as [`Platform::Fix`], then stop it; a later `Locate`
    /// moves the end, and one at or before now ends the search at once
    /// (spec "Position", "Beats").
    Locate(Instant),
    /// A protocol event for logs and the simulator's metrics; a driver may
    /// ignore it.
    Trace(Trace),
    /// The node seeks this image's table, block 0: the driver keeps the
    /// pieces that come for it in memory, those of the image it sought
    /// last if it is the same, else none, and a table that proved stays
    /// proven. Once they are in it decodes and checks them, and answers
    /// [`UpdateStore::Proof`] (spec "Updates over the mesh").
    Seek(Image),
    /// Gather this image, whose block 0 the driver said proves it
    /// ([`UpdateStore::Proof`]): the store begins it with that table, in
    /// place of any gather, once it has read what a reset left, so that a
    /// gather it kept of this image goes on, and answers
    /// [`UpdateStore::Gather`]. A store that cannot take an image now, or a
    /// driver that no longer holds that table proven, does not answer; the
    /// core asks again at its next seek of the image.
    Gather(Image),
    /// Keep this piece until its block decodes: block 0's is of the table
    /// sought ([`Action::Seek`]), any other of a block the node gathers,
    /// answered with [`UpdateStore::Block`]. Each piece comes once.
    StorePiece(Piece),
    /// Transmit this piece frame as [`Action::Transmit`] does, after
    /// writing into it, from [`crate::wire::PIECE_HEADER_LEN`] on, the
    /// bytes of the piece its header names, of the image the node holds;
    /// report `Event::TxDone`.
    Serve(Frame),
}

/// What became of the piece due after a slot heartbeat ([`Trace::SlotPiece`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotPiece {
    /// It went.
    Sent,
    /// Its channel's pace held it, shared with others heard there.
    SharedPace,
    /// Its channel's pace held it, the node's own last piece there.
    OwnPace,
    /// Its pace on its two channels held it.
    Channels,
    /// The next piece was for another channel.
    OtherChannel,
    /// The bucket could not pay it with the reply reserve left.
    Bucket,
    /// Listen-before-talk found the channel busy.
    ChannelBusy,
    /// The radio was not free in time, or a wait was under way.
    Late,
}

/// Why a sleepy node listens for its anchor (spec "Relay choice").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListenWhy {
    /// The watch after its misses would be a rotation wide, or, with no
    /// place, it kept the anchor unheard and missed it twice.
    Silent,
    /// The anchor turned carried or sleepy, and no other relay is live.
    AnchorLeft,
    /// It booted with the anchor stored: two worst-case rotations, longer
    /// while the anchor sends to it, kept only by its heartbeat.
    Reboot,
}

/// How a listen for the anchor ended (spec "Relay choice").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Listened {
    /// A frame of the anchor was heard, or, after a reboot or kept
    /// unheard, a heartbeat of it that times its slots: kept.
    Heard,
    /// The strongest relay that holds mail heard taken: after a reboot,
    /// heard by a heartbeat, and another than the anchor.
    Took,
    /// No relay heard: in anchorless mode.
    Anchorless,
    /// With no place, no relay heard: kept until it hears a frame.
    Unheard,
    /// With no place and its anchor carried or sleepy, no relay heard:
    /// without an anchor.
    Left,
}

/// Why a sleepy node gave up its anchor for none (spec "Relay choice").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorlessWhy {
    /// A listen for the anchor heard no relay: a placed node's, or one
    /// with no place whose anchor holds no mail.
    Listen,
    /// The anchor turned carried or sleepy, and no other relay is live,
    /// with the research switch `sleepy_listens`, which checks nothing.
    AnchorLeft,
    /// It turned sleepy, and no relay that holds mail is live.
    TurnedSleepy,
}

/// Why a heartbeat was skipped ([`Trace::HeartbeatSkipped`]). A relay's
/// slot heartbeat is skipped once it cannot start within the lateness
/// after its slot (spec "Heartbeat", slots), for what held it last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipCause {
    /// Its last check found the channel busy, and the next would begin
    /// too late.
    Busy,
    /// Its last check was held for a reception in progress and cleared
    /// too late.
    Reception,
    /// The bucket deferred it past the lateness.
    Bucket,
    /// Another heartbeat held the radio past the lateness.
    Heartbeat,
    /// The node's own other sends held the radio past the lateness: a
    /// hand-over awaiting its ACK, an ACK, a piece or a status ask.
    Sending,
}

/// A protocol event worth recording, emitted where it happens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trace {
    /// What became of the piece due after this relay's slot heartbeat on
    /// its home channel (spec "Updates over the mesh").
    SlotPiece(SlotPiece),
    /// The home channel changed (spec "Channel at boot", "Channel moves").
    HomeChannelMoved {
        /// Previous home.
        from: Channel,
        /// New home.
        to: Channel,
    },
    /// A heartbeat was skipped: it found its channel busy, or a relay's
    /// slot heartbeat could not start within its lateness (spec
    /// "Heartbeat").
    HeartbeatSkipped {
        /// The channel it was for.
        channel: Channel,
        /// It was a relay's slot heartbeat.
        slot: bool,
        /// Why: only a slot heartbeat skipped for a busy channel counts
        /// toward the reset of a radio that reads every channel busy
        /// (spec "Heartbeat"). Any other heartbeat is skipped for a busy
        /// channel only.
        cause: SkipCause,
    },
    /// A relay's slot heartbeat goes to the radio (spec "Heartbeat",
    /// slots), its instants on this node's clock. A bench pairs `start`
    /// with the driver's account of the transmission to measure
    /// `radio::TX_START`, and `slot` with it to measure how late a slot
    /// heartbeat on a clear channel starts.
    SlotHeartbeat {
        /// The slot's channel.
        channel: Channel,
        /// The slot.
        slot: Instant,
        /// When it starts, as the core reckons it: its timing is from
        /// `slot` to here.
        start: Instant,
        /// The timing it carries: none if on time, else its lateness in
        /// units of `wire::TIMING_UNIT`.
        timing: Option<u16>,
        /// It is another heartbeat, an answer or one of a change or a
        /// move, that became the slot's.
        promoted: bool,
    },
    /// A status frame found its channel busy and was given up (spec
    /// "Neighbour status").
    StatusGivenUp {
        /// The neighbour it was for.
        to: NodeId,
        /// It was an answer; else an ask.
        answer: bool,
    },
    /// A heartbeat heard on `channel` whose channel bits say it was sent on
    /// another was rejected whole (spec "Heartbeat").
    OffChannel {
        /// Its sender.
        id: NodeId,
        /// The channel it was heard on.
        channel: Channel,
    },
    /// The duty-cycle budget held a heartbeat back (spec "Duty cycle cap").
    HeartbeatDeferred {
        /// When the budget may next allow it.
        until: Instant,
    },
    /// This node dropped the message (spec "Forwarding").
    Dropped {
        /// The message.
        msg_id: MsgId,
        /// Why.
        reason: DropReason,
    },
    /// A DATA packet was refused for what `reason` names
    /// (spec "Receiving DATA"). Not a drop: the sender still holds it.
    Refused {
        /// The message.
        msg_id: MsgId,
        /// Why.
        reason: Refused,
    },
    /// The receiver of a hand-over refused it (spec "Bans").
    TurnedAway {
        /// The message.
        msg_id: MsgId,
        /// The refusing node.
        by: NodeId,
    },
    /// The duty-cycle budget held a hand-over back (spec "Duty cycle cap").
    HandOverDeferred {
        /// The message.
        msg_id: MsgId,
        /// When the budget may next allow it.
        until: Instant,
    },
    /// A neighbour acknowledged the message (spec "Next hop").
    Forwarded {
        /// The message.
        msg_id: MsgId,
        /// The neighbour.
        to: NodeId,
        /// The count it carried (spec "Hop count").
        hops: crate::wire::Hops,
        /// The transmissions the hand-over took, the last one answered
        /// (spec "Hand-over").
        attempts: u8,
    },
    /// This node began a notice of a message (spec "Notices"): told to
    /// its application here, or moved its record and queued or held the
    /// notice toward its origin, or lost it at once, for a sleepy parent
    /// it does not hear ([`Trace::Dropped`]).
    NoticeBegun {
        /// The message it tells of.
        of: MsgId,
        /// What it tells.
        kind: crate::wire::NoticeKind,
    },
    /// The parent took a notice from this node (spec "Notices"); a notice
    /// lost is [`Trace::Dropped`] with the notice's own ID
    /// ([`MsgId::notice`]).
    NoticePassed {
        /// The message it tells of.
        of: MsgId,
        /// What it tells.
        kind: crate::wire::NoticeKind,
        /// The parent.
        to: NodeId,
        /// A sleepy parent, which took it from the delivery queue.
        sleepy: bool,
    },
    /// The parent acknowledged a returned message (spec "Return to parent").
    ReturnedToParent {
        /// The message.
        msg_id: MsgId,
        /// The parent.
        to: NodeId,
        /// A sleepy parent, which took it from the delivery queue.
        sleepy: bool,
        /// The transmissions the hand-over took, the last one answered
        /// (spec "Hand-over").
        attempts: u8,
    },
    /// The receiver of a hand-over answered seen (spec "The ACK").
    Seen {
        /// The message.
        msg_id: MsgId,
        /// The receiver.
        by: NodeId,
    },
    /// A DATA of a message this node has a record of was answered, and
    /// was not a retransmission (spec "Receiving DATA" cases 4 to 6).
    Copy {
        /// The message.
        msg_id: MsgId,
        /// From a neighbour this node handed the message to: a return.
        returned: bool,
        /// This node holds another copy, which goes on (case 4).
        merged: bool,
        /// Answered seen: this node holds none and the copy stays with
        /// its sender (case 6).
        seen: bool,
    },
    /// Listen-before-talk gave up on the receiver's channel (spec
    /// "Hand-over").
    ChannelBusy {
        /// The message.
        msg_id: MsgId,
        /// The receiver.
        to: NodeId,
        /// When the hand-over listens again.
        until: Instant,
    },
    /// Every attempt of a hand-over went unanswered (spec "Hand-over").
    HandOverFailed {
        /// The message.
        msg_id: MsgId,
        /// The neighbour.
        to: NodeId,
        /// The neighbour is demoted or gone, so the message moves on;
        /// else it waits for the ban and goes to the same neighbour again.
        moves_on: bool,
    },
    /// A neighbour was demoted (spec "Neighbour table").
    Demoted {
        /// The neighbour.
        neighbour: NodeId,
    },
    /// The gate found a message's wait here for its way on
    /// (spec "Send queue").
    WayWait {
        /// The wait.
        wait: Duration,
        /// It passed the budget and the message was refused.
        refused: bool,
    },
    /// A refusal for want of a way on gave its sender a place in that
    /// neighbour's line (spec "Bans").
    InLine {
        /// The neighbour, the way on.
        neighbour: NodeId,
        /// The wait told.
        wait: Duration,
        /// The service time the place was spaced by.
        service: Duration,
        /// This relay is at its duty-cycle cap (spec "Duty cycle cap").
        at_cap: bool,
    },
    /// A newcomer to the full neighbour table took the place of an entry
    /// (spec "Neighbour table").
    GaveWay {
        /// The entry that gave way.
        neighbour: NodeId,
        /// The newcomer.
        to: NodeId,
        /// The eviction step that gave the place.
        step: crate::tables::neighbours::GaveWay,
    },
    /// A demoted neighbour answered this relay (spec "Neighbour table").
    Answered {
        /// The neighbour.
        neighbour: NodeId,
    },
    /// A DATA addressed to this node went unanswered: its reply could
    /// not be afforded, or another was owed (spec "The ACK").
    Silent {
        /// Its message.
        msg_id: MsgId,
        /// Another reply was owed.
        owed: bool,
    },
    /// The node a message was held for took it (spec "Delivery").
    Delivered {
        /// The message.
        msg_id: MsgId,
        /// The node.
        node: NodeId,
        /// How it went.
        by: Delivery,
    },
    /// A fixed node had the first of a run of far fixes (spec "Position").
    FarFix,
    /// The node turned carried, or fixed again (spec "Position").
    Carried {
        /// Carried now; else fixed.
        carried: bool,
    },
    /// A sleepy node's anchor turned carried, and the node leaves it
    /// (spec "Relay choice").
    AnchorCarried,
    /// A relay on battery with no place leaves to turn sleepy (spec "Sleepy
    /// nodes").
    UnplacedOnBattery,
    /// A sleepy node that does not know its anchor's position asked the
    /// anchor for its status (spec "Beats").
    AnchorAsked,
    /// The first answer from the anchor after such an ask came; `taken`:
    /// it told the anchor's position, which is now the node's address
    /// (spec "Beats").
    AnchorTold {
        /// Its address agreed with the anchor's short position.
        taken: bool,
    },
    /// The `Action::Transmit` that follows is a heartbeat for a turn to
    /// sleepy or relay, a change of the node's carried flag, or of a
    /// relay's position, to a map point set or a fix taken as its place;
    /// not for a map point cleared (spec "Heartbeat", a heartbeat at a
    /// change).
    Changed,
    /// The `Action::Transmit` that follows is a relay's answer to a ping
    /// or to a node in anchorless mode (spec "Heartbeat").
    Answer,
    /// A sleepy node heard its anchor's slot heartbeat on time and listens
    /// for the piece after it: it seeks or gathers the image the anchor's
    /// section names, which holds a block it lacks (spec "Updates over
    /// the mesh").
    PieceListen,
    /// A burst begins: the bucket pays for its heartbeats, which go one
    /// after another from now, each traced [`Trace::Burst`] as it is sent
    /// (spec "Heartbeat").
    BurstBegins,
    /// The `Action::Transmit` that follows is a heartbeat of a burst
    /// (spec "Heartbeat").
    Burst,
    /// A relay on battery is carried; it turns sleepy (spec "Sleepy nodes").
    CarriedOnBattery,
    /// A relay on battery reached its low battery level; it turns sleepy.
    BatteryLow,
    /// The node turned sleepy, or a relay, by its power
    /// (spec "Sleepy nodes"); not while it boots.
    Role {
        /// Sleepy now; else a relay.
        sleepy: bool,
    },
    /// A person forced the node's role (`Platform::ForceRole`).
    Forced {
        /// Sleepy; else a relay.
        sleepy: bool,
    },
    /// A sleepy node listens a worst-case rotation for its anchor (spec
    /// "Relay choice").
    AnchorListen {
        /// Why.
        why: ListenWhy,
    },
    /// A sleepy node with no watch for its anchor counted a worst-case
    /// rotation without it as a miss (spec "Relay choice"): kept unheard,
    /// with no place, if `unheard`, else with no timing for it.
    AnchorRotationMissed {
        /// Kept unheard.
        unheard: bool,
    },
    /// The listen for the anchor ended (spec "Relay choice").
    AnchorListened {
        /// What the node does.
        outcome: Listened,
    },
    /// A sleepy node gave up its anchor for none: it is in anchorless mode
    /// (spec "Sleepy nodes alone").
    Anchorless {
        /// Why.
        why: AnchorlessWhy,
    },
    /// A relay that rests its GPS and watches its radio closed a rotation
    /// of surprises (`node/relay/gps.rs`, spec "Beats").
    MoveSign {
        /// The heartbeats of fixed relay neighbours in it.
        surprises: u8,
        /// The sum of their squared surprises over the variance fading
        /// gives them, in thousandths.
        sum_milli: u32,
        /// Whether the sum passed its point, and a search is due.
        moved: bool,
    },
    /// A window in which a sleeping node woke for its anchor's heartbeat
    /// ended (spec "Relay choice").
    AnchorWatch {
        /// Whether the heartbeat was heard in the window.
        heard: bool,
        /// When it started against the time expected, µs, negative if
        /// before.
        offset_us: i32,
        /// How long the node listened in the window.
        listened: Duration,
    },
    /// A return to a sleepy parent entered the delivery queue, to go in
    /// that node's window (spec "Return to parent").
    ReturnHeld {
        /// The message.
        msg_id: MsgId,
        /// The parent.
        node: NodeId,
    },
    /// A message for another node entered the delivery queue (spec
    /// "Delivery queue").
    Queued {
        /// The message.
        msg_id: MsgId,
        /// The node.
        node: NodeId,
    },
    /// A forward refused by a neighbour leaving the air waits for it in the
    /// delivery queue (spec "Delivery queue").
    Waits {
        /// The message.
        msg_id: MsgId,
        /// The neighbour.
        node: NodeId,
    },
    /// A message that waited for a neighbour leaving the air went into
    /// the send queue (spec "Delivery queue").
    Released {
        /// The message.
        msg_id: MsgId,
    },
    /// A message the node held for another went into its send queue as a
    /// forward when it turned sleepy (spec "Sleepy nodes").
    HandedOn {
        /// The message.
        msg_id: MsgId,
    },
    /// A delivery left the send queue to wait in the delivery queue for
    /// its node's next beat (spec "Delivery queue").
    DeliveryWaits {
        /// The message.
        msg_id: MsgId,
        /// The node.
        node: NodeId,
        /// Its hand-over started and every attempt went unanswered;
        /// otherwise the node had stopped listening before it started.
        tried: bool,
    },
}
