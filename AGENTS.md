# Contributor guide

Rules for anyone, human or agent, who changes this repository.

## Working with the user

Give an honest, considered opinion. Do not treat a claim as correct because the user made
it or seems to want it. Verify what can be verified, question what looks wrong, and state
tradeoffs in terms of goals and principles, not only "option A or option B".

Run `date` to know the day.

## Where things are

Read `README.md` first, then `DEVELOPING.md` for the code's layout and how to build it.
The manual for people who use bark is `site/manual.html`, a page of the project's site;
keep it true when what a person sees or does changes. The site's pages are translated by
hand, each language in a folder of its own, `site/sv/` and `site/uk/`: change them with the
English page. The protocol specification is `docs/protocol.md`; it is edited
together with the code it describes. Decisions are numbered D1, D2, ... in
`docs/roadmap.md` so they can be cited and revisited. The contract between the protocol core
and its drivers is `docs/core-interface.md`.

## Design

Simple, principled, correct design and code come first. Derive constants from the radio,
the datasheet or the regulation and cite the source; no magic numbers.

Prefer what the hardware and people actually do over assumptions.

Do not postpone technical debt. Change the architecture when correctness needs it;
"smallest diff" is not a goal.

Do not optimise before the algorithm is correct and simple. Verify every optimisation.

The simulator and the firmware run the same protocol core. If a behaviour cannot be
expressed in the core, it does not go in the firmware either.

The protocol core does not allocate and has no external routing dependency.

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

## Versions before the first deployment

Until a node or an app build goes to someone outside the project, the numbers that promise
compatibility stay at 1: the format of packets on the air, and the phone link's version and
`oldest`. Nobody speaks an older form, and every board and phone is updated together.

The numbers that order builds keep counting: the firmware image's version, which nodes act
on and which names one build only, and the app's build number. So do the layouts of stored
data, on the phone and on the node, and a change to the link's attribute table, which a
bonded phone keeps a copy of: there a device meets what it kept itself.

The version rule is tested on purpose, by a build that claims a later version (roadmap D208).

After the first deployment, a change an older node or app cannot follow goes out in two
releases: the first understands the new form and does not send it, and the second sends it
once the first has spread. What that takes in each place two versions meet, and what the
protocol still lacks for it, is in `docs/compatibility-2026-11-22.md`.

## Writing

Describe mechanisms in their own terms. Never name other projects as the origin of code or
ideas, in code, comments, docs or commit messages. A dated research note may cite another
project as the source of a fact, such as a pin assignment.

Documents describe what we do. Mention an alternative only when it is obvious or very
common and a reader would otherwise ask why not.

Comments say why, not what. The code says what. Keep comments as short as they can be while
still readable by a programmer who does not know this project.

Documents other than comments (`README.md`, this file, `docs/`) use plain English in plain
phrasing, ordinary words for things, and no project jargon. Use the fewest words that say
the thing clearly and without mystery.

Order a document so that each section builds only on the sections before it, and refer
back rather than forward wherever the order allows. Say each thing once, in the section
it belongs to, and refer to it from elsewhere. Write as tersely as a software or radio
engineer who has not seen the project can still read, and no terser.

`README.md` is the project's front page, for a reader who knows nothing of the subject;
`DEVELOPING.md` is for those who build it. This file is the contributor guide and ruleset.
`docs/` holds design, research and decisions, each dated.

## User interface

What a person sees in the app or on a node's screen is clear, simple and self-explanatory:
it shows no more choices than the moment needs, uses ordinary words rather than the
protocol's, and gives a plain way to learn more about anything that is not obvious, a help
sheet or a line of explanation, where the thing is shown.

Copy is short. A line says one thing in as few words as carry it; a dialog says what will
happen and no more; the reasons and the detail go behind the help, for whoever asks. People
do not read long messages, so a long one is a message nobody gets. A polish run checks the user
interface against this as it checks the code and the documents against the sections above.

## Commits

Small, reviewed commits that each tell one story. Run `cargo test --workspace` and
`cargo clippy --workspace --all-targets` clean before each. Before committing, check that no
file names another project as a source.
