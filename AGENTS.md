# Contributor guide

Rules for anyone, human or agent, who changes this repository.

## Working with the user

Give an honest, considered opinion. A claim is not correct because the user made it or
seems to want it: verify what can be verified, question what looks wrong, and state
tradeoffs in terms of goals and principles.

Run `date` to know the day.

## Where things are

| | |
|---|---|
| `README.md` | the front page, for a reader who knows nothing of the subject; read it first |
| `DEVELOPING.md` | the code's layout and how to build it |
| `docs/protocol.md`, `docs/phone-link.md`, `docs/usb.md` | the specification: the radio, the phone link, the host on USB; edited together with the code it describes |
| `docs/roadmap.md` | the decisions, numbered D1, D2, ..., so that they can be cited and revisited |
| `docs/node.md` | what a node does that no other device depends on: screen, battery, stored state |
| `docs/core-interface.md` | the contract between the protocol core and its drivers |
| `docs/` | design, research and decisions, each dated |
| `site/manual.html` | the manual for people who use bark; keep it true when what a person sees or does changes |
| `site/sv/`, `site/uk/` | the site's pages translated by hand; change them with the English page |

## Design

Everything says what is true, and nothing is there that is not needed.

- A message declares state or asks for behaviour, honestly when sent. A flag or field
  means one thing and is set whenever it holds; it is never bent to get a behaviour
  from its hearers.
- A bounded delay may be accepted, and is then stated. A lost message or a false
  state is a fault.
- Nodes with nothing set up around them still work.
- Before adding a rule, a signal or a special case, use what is already known or
  sent, or remove the cause. A measurement decides, for an addition and for a
  removal. A proposal gives what goes wrong, with figures, before the rule that
  mends it.
- Simple, correct design comes first. Change the architecture when correctness needs
  it: "smallest diff" is not a goal, and technical debt is not postponed.
- Derive constants from the radio, the datasheet or the regulation, and cite the
  source. No magic numbers.
- The simulator and the firmware run the same protocol core, which does not allocate
  and has no external routing dependency. A behaviour that cannot be expressed in the
  core does not go in the firmware either.

## Changing the protocol

The user clears every change to the protocol before it is built. A change is made in
this order, and each step is written down as it is done, in a dated note in `docs/`
that also holds the plan:

1. Write the change as a list: for each thing, how it is and how it will be.
2. Read every section of the specification the change reaches; then change the
   specification, so that it reads as if written with the change from the start.
3. Have agents review the specification's change, set to break it and to edit it hard,
   apart from each other. Weigh what they find; correct; review again after a large
   correction.
4. Read the code the change reaches and plan its change: the shape the code should
   have, not the smallest diff.
5. Agents build, each in its own checkout. Review their work, then have other agents
   review it adversarially, before it lands.
6. Run the simulations before anything reaches `main`, then the boards and a phone.

## Versions

No release has gone to anyone outside the project yet (2026-12-18): every board and
phone is updated together, and no change has to be one an older node or app can
follow. Write the release's number here when the first one does go out. From it on, an
older node or app may meet a newer one for real, and nodes update themselves over the
mesh while a phone updates only when its owner acts.

In force now:

- A change raises the version of what it changes in the same commit: the format of
  packets on the air, the phone link, a layout of stored data.
- The phone link's version is raised with every change to its table of
  characteristics, of which a bonded phone keeps a copy, and each side's `oldest` is
  the oldest version it still serves.
- The firmware image's version and the app's build number order builds and rise with
  each release.

From the first release that goes out:

- A change an older node or app cannot follow goes out in two releases: the first
  understands the new form and does not send it, the second sends it once the first
  has spread (`docs/compatibility-2026-11-22.md`).
- A review of a packet, a link value or a stored layout asks whether an older side
  can follow it.

## Writing

- Describe mechanisms in their own terms. Never name another project as the origin of
  code or ideas, in code, comments, documents or commit messages. A dated research
  note may cite one as the source of a fact, such as a pin assignment.
- Documents describe what we do. Mention an alternative only when it is obvious or
  very common and a reader would otherwise ask why not.
- Comments say why; the code says what. Keep them as short as a programmer who does
  not know the project can still read.
- Documents use plain English and ordinary words, with no project jargon: as terse as
  a software or radio engineer who has not seen the project can still read, and no
  terser.
- Order a document so that each section builds only on those before it, and refer
  back rather than forward where the order allows. Say each thing once, in the section
  it belongs to, and refer to it from elsewhere.
- Cite a section of the specification by its name, never its number.

## User interface

What a person sees in the app or on a node's screen is clear and self-explanatory: no
more choices than the moment needs, ordinary words rather than the protocol's, and a
plain way to learn more, a help sheet or a line of explanation, where the thing is
shown. A press or a tap is acted on or answered, never ignored, and nothing is
offered that would be.

Copy is short. A line says one thing; a dialog says what will happen and no more; the
reasons go behind the help. People do not read long messages. A polish run checks the
interface against this as it checks the code and the documents.

## Commits

Small, reviewed commits that each tell one story. Before a commit to `main`, run what
CI runs (`.github/workflows/ci.yml`) and check that no file names another project as
a source.
