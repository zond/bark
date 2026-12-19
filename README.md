# bark

Small radios, called nodes, that carry text messages across a city when
the phone network and the internet are down.

You write in an app on your phone. The phone talks over Bluetooth to a
node, a pocket-sized radio with a small screen. Nodes pass each message
from one to the next until it reaches the person you wrote to. There is
no server, no account and no SIM card: the nodes are the whole network.

**[Read the manual](https://zond.github.io/bark/manual.html)** to set up
a node and the app. The app itself is on the
[project's page](https://zond.github.io/bark), which every node's screen
shows as a QR code. Both pages are also in Swedish and Ukrainian.

## How it works, briefly

- **Nodes.** A node is a LILYGO T-Echo, a ready-made device with a
  radio, GPS, a battery and a screen like an e-reader's. It sends on
  433 MHz, a radio band anyone may use without a licence in the EU and
  Ukraine at the low power bark uses.
- **Relays and pocket nodes.** You give a node one of two roles by how
  you use it. A **relay** is put somewhere, on a windowsill, a roof or a shelf,
  and left plugged in to a USB cable with power: it passes on everyone's
  messages. A **pocket node** is carried,
  on its battery: it saves power by sleeping
  most of the time, and sends and receives through a relay near it.
- **Messages travel toward a place.** A relay stays put and knows its
  **place**, its position on the map, from its GPS or set by hand in the
  app. Each message is sent toward a place, and each node passes it to
  the nearby node closest to that place. Messages for a pocket node go to
  the place of the relay it talks through.
- **Addresses and cards.** An **address** is a node's place and its ID,
  the code on its screen. The app puts your address on your **card**, a
  QR code that others scan to write to you. Nothing is registered and
  the network keeps no list of people: anyone who has your card can
  write to you.
- **A home.** As you carry a pocket node from relay to relay, its
  address changes with it. So you can make a relay your **home**: it
  stays put plugged in, its address goes on your card, and it keeps your
  messages and sends them on to you, anywhere the network reaches.
- **Public nodes.** A café, a library or a school can put up a node
  that anyone nearby can use with the app, without owning one.
- **Private messages.** The app encrypts every message so that only the
  person it is for can read it.

## What you need

- A LILYGO T-Echo for 433 MHz, or a public node near you.
- An Android phone.

## What to expect

bark is built for when the phone network and the internet are gone,
not as a replacement for your usual messenger.

- **Text only, and slow.** Messages are short and can take a while
  when the network is busy. There are no pictures, calls or groups.
- **No promise of arrival.** The app shows two checks once their node
  has taken your message. One check does not mean it is lost: that news
  does not always come back.
- **Open, not built to resist attack.** Messages are encrypted, but
  the network itself is open: anyone with a radio nearby can see which
  nodes are where, and can disturb the nodes around them.
- **A prototype.** It works in our tests and on a few nodes in daily
  use. It has not yet been tried with many people in a real city.

## Status (2026-12-16)

The node software, the Android app and a simulator of a whole city's
network are written, and releases are published; v54 is the latest. A
few nodes run it on a test table and on a roof, and the test nodes
update themselves over the radio. The next release goes first to
neighbours in Sweden.

## The name

Darwin's bark spider (*Caerostris darwini*) of Madagascar builds the
largest orb webs known, across rivers, on lines up to 25 m long, from
the toughest silk measured. A big web from small, cheap threads.

## For developers

- [`DEVELOPING.md`](DEVELOPING.md): the code's layout, how to build it,
  how releases are made, and what to read first.
- [`docs/protocol.md`](docs/protocol.md): the specification.
- [`docs/roadmap.md`](docs/roadmap.md): every decision and its reason.
- [`AGENTS.md`](AGENTS.md): the rules for anyone who changes the
  repository.
