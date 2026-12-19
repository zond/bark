# Developing bark

For people who want to read, build or change the code. What bark is and
how to use it: `README.md` and the manual, `site/manual.html`. The rules for changes:
`AGENTS.md`.

## Status (2026-12-16)

The protocol core, the simulator, the firmware and the Android app are
written. The simulator runs a city's collision domain, 28 km² with 270
relays and 20 000 sleepy nodes, at the design's rate and above; what it
measured, and the decisions it led to, are in `docs/roadmap.md`. The
firmware runs on four T-Echo boards on the bench: a relay on USB, and on
battery a relay until its battery is low if it stands still, sleepy if
carried, behind a loader that swaps in new images, which reach a node
signed from the phone, from its neighbours over the mesh, or over USB.
A node serves up to eight paired phones and, unless they make it
private, any other phone as a guest. Releases carry the firmware and
the app, v54 the latest (Releases, below).

The bench has measured the radio's timings, capture and a still link's
fading (`docs/bench-*.md`), the swap under resets, pairing, and updates
from the phone and over the mesh (`bark-fw/README.md`, "Verified and
unverified"), and runs the routing, sleepy nodes and updates on the
boards together in the scenarios of `bark-fw/bench/`. What is shown on
the boards, what is still owed and what comes next: `docs/status.md`.

## Reading

In order:

1. `docs/protocol.md`: the specification. Radio, channels, neighbour
   discovery, routing, sleepy nodes, the phone link and the app's
   payload, the mailbox, updates over the mesh, packet formats, open
   items.
2. `docs/roadmap.md`: phases, decisions taken, open questions, and the
   reasons behind each decision; `docs/spec-reasons-2026-11-21.md` holds
   the spec as it read with its reasons, and
   `docs/spec-reasons-2026-11-11.md` what an earlier cut removed.
3. `docs/core-interface.md`: the contract between the protocol core and
   its drivers (simulator, firmware).
4. `docs/simulator-design.md`: the simulator.
5. `docs/implementation-research-2026-10-14.md`: what exists in the Rust
   ecosystem, hardware facts, and corrections to the specification.
6. `docs/reception-research-2026-10-15.md`: how the simulator decides
   that a packet near sensitivity is lost.
7. `docs/firmware-adapter-2026-10-15.md`: the loop that runs the core on
   the board, and what happens to frames that arrive while it is busy.

## Layout

```
bark-proto/   no_std protocol core: packet codecs, tables, routing, MAC state
              machine. No I/O of its own: no executor, no radio driver, time
              passed in, no allocation. docs/core-interface.md is its contract.
bark-node/    no_std: what one node does above the core, the same on a
              board and in the simulator: who sent a message, the install
              of an image, and what the core holds kept across it.
bark-driver/  no_std loop that drives the core against a radio and a clock;
              the firmware runs it on the board, its tests on the host
              against a fake radio.
bark-link/    no_std: the values of the phone link's BLE service, shared by
              the firmware and the tests (protocol.md, "Phone link").
bark-screen/  no_std: what a node's e-paper shows, the picture built from
              its state; tested on the host (bark-fw/README.md, Display).
bark-app-layer/
              no_std: what the app puts in a payload, its keys, forms,
              records and card, and the home node's mailbox; its
              vectors.json is what the app's tests check (protocol.md,
              "Phone link", "Mailbox").
bark-log/     no_std: the `log` crate as the firmware and bark-driver call
              it, its lines without the file and line the node's log
              never prints.
bark-sim/     discrete-event simulator and scenario runner (std, host): an
              engine and the parts around it (simulator-design.md,
              "Architecture").
bark-fw/      T-Echo firmware: embassy-nrf around bark-driver and
              bark-proto, and the phone link's BLE stack (TrouBLE over
              Nordic's controller).
              Its own Cargo workspace, cross-compiled. In it,
              `board/` is the board's pins and its external flash on
              them, which the loader uses too; `parts/` what the
              node and the console both run, the radio first;
              `logic/` the firmware's decisions as functions of plain
              values, tested on the host; `console/` the measurement
              console, a program of its own; `src/ble/` the phone link.
bark-loader/  the loader the board's bootloader starts: swaps in a staged
              firmware image and swaps it back if it does not confirm
              itself. Its own Cargo workspace, cross-compiled.
bark-image/   no_std: the flash layout, the image header and the swap,
              shared by the firmware, the loader and their build scripts;
              the code an update travels in over the mesh and the store
              of its pieces; tested on the host.
bark-app/     Flutter Android app for the phone link, sealing its texts end to
              end (bark-app-layer).
bark-cli/     `bark`, a phone on the command line: does what the app does
              over the phone link, from a Linux computer's Bluetooth
              (bark-cli/README.md).
docs/         design notes, research, decisions.
```

Every node runs the same protocol, and what it does follows its power
and its motion. A relay, a node on USB or another supply, forwards a
message to the neighbour closest to the destination's position,
backtracks around gaps, and expects an acknowledgement from every hop.
Overload is refused back toward the sender's app with a time to try
again; nothing the network has taken is dropped for its age, except a message its
destination node has not taken within ten minutes of reaching the node that holds it for
it. The sender of such a message is told if it asked to be (a text does) and the notice
reaches it, which it seldom does for a guest. A sleepy node, on battery,
heartbeats rarely to the relay it has chosen, which holds its messages
until it listens. The protocol core has no external routing dependency (roadmap D1).

## Building

Host (the core, the simulator and the image's layout and swap), stable
Rust:

```
cargo test --workspace
```

The firmware and the loader, each its own workspace, so that the host
workspace never cross-compiles:

```
(cd bark-fw && RUSTC_BOOTSTRAP=1 cargo build --release)
(cd bark-loader && cargo build --release)
```

`rustup` fetches the compiler each names (`rust-toolchain.toml`). The
variable lets that stable compiler take the options that make a panic a
trap (`bark-fw/.cargo/config.toml`); every build of the firmware needs it.

A build for the bench alone, which also takes images signed by the bench
key, is made with `BARK_BENCH_ONLY=1`
(`bark-fw/README.md`).

See `bark-fw/README.md` for packaging the UF2, with the loader, and
flashing.

`.github/workflows/ci.yml` runs the checks every commit must pass
(`AGENTS.md`, "Commits"), with the firmware's and the app's, on every
push to main and every pull request.

## Releases

The project's page, `https://zond.github.io/bark`, built from `site/`
by `.github/workflows/pages.yml`, links the latest release's app and
the manual, `site/manual.html`; each node's screen shows the page's
address as a QR code. Each page has a hand-kept translation in
`site/sv/` and `site/uk/`; `site/lang.js` sends a reader of an English
page to their browser's language where there is one.

A tag `v<N>`, N a positive integer, makes release N:
`.github/workflows/release.yml` builds the firmware, the loader, the
measurement console and the Android app, and attaches them to a GitHub
Release whose notes say which file is for what. A board or a phone
takes an update only above the version it runs, so each tag is above the
last:

```
git tag v1 && git push origin v1
```

A release carries two versions, the node firmware's and the app's, and
names them in `release.json`, `{"release": N, "app": A, "firmware":
F}`. A side whose files changed since the previous release
(`scripts/release-changed.sh` says which files count) is built as
version N; one that did not keeps the previous release's files and
version. So an app fix makes no new image for every node to gather and
swap in, and a firmware fix makes no phone download the app again. A
tag that changes neither makes no release.

The app is signed with a release key held in three repository secrets.
Android takes the key as the app's identity, so it is made once and kept,
outside the repository and backed up: an app signed with another key
cannot be updated, only uninstalled and installed again. To make it and
store it:

```
keytool -genkeypair -keystore bark-release.jks -alias bark \
    -keyalg RSA -keysize 4096 -validity 10000
base64 -w0 bark-release.jks | gh secret set ANDROID_KEYSTORE_BASE64
gh secret set ANDROID_KEYSTORE_PASSWORD   # the password given to keytool
gh secret set ANDROID_KEY_ALIAS --body bark
```

The keystore keytool makes has one password for the store and the key,
and the workflow uses it for both.

The firmware image a node stages is signed too, with a key of its own
in the secret `BARK_SIGNING_KEY`, whose public key every firmware holds
from `bark-fw/keys/project.pub`: a node stages only an image signed by
a key it holds. `bark-fw/README.md`,
"Updates", Keys, says how to make it, where to keep it and how to
replace it.
