# The app's interface against the rules

*2026-12-12. The app read screen by screen against the contributor guide,
"User interface" (good-order plan, phase 8). What was found, and how each is
to be mended. "Plain" is a change of text or of what is shown; "link" needs
the node or the phone link; "design" is for the owner. Nothing here is built
yet unless marked.*

## Shown and not true

| | where | what | mend | |
|---|---|---|---|---|
| 1 | the node's status line | "Hears 1 node" while a sleepy node's anchor is silent, for up to 34 minutes | the count leaves a silent anchor out | built 2026-12-12 |
| 2 | the status line and a waiting text | a node with no relay in reach shows a count and "Waiting for a node" with no reason | say that no relay is in reach and that texts wait | built 2026-12-12 |
| 3 | the first screen | "Connected to … as a guest" stays while Bluetooth is off | no guest node without Bluetooth | built 2026-12-12 |
| 4 | the first screen | "Connected … as a guest" between visits, with no link up | "Using … as a guest" | built 2026-12-12 |
| 5 | paired nodes | "Not in reach" with Bluetooth off, and when the node is heard too weakly | no state without Bluetooth; "Too weak here" | built 2026-12-12 |
| 6 | this node's place | a sleepy node's anchor's place shown as "From its GPS" | say it is its anchor's | built 2026-12-12 |
| 7 | the map, a neighbour | the distance measured from latitude 0, longitude 0 for a sleepy node with no fix | no distance without the node's own place | built 2026-12-12 |
| 8 | my card | "names the node you use now" when it names none, or the last | say which | built 2026-12-12 |
| 9 | the map | "Looking for nearby nodes…" for a burst taken and then given up | the node tells the app | link |
| 10 | "found no way there" | the help blames only the recipient's node or address | name the nodes between as well | built 2026-12-12 |
| 11 | backup | the 12 words count as written down when the dialog is dismissed | only on "I wrote them down" | built 2026-12-12 |

## A tap with no answer

| | where | what | mend | |
|---|---|---|---|---|
| 12 | a chat | Send with an empty field does nothing | the button off while empty | built 2026-12-12 |
| 13 | a chat's menu | "Send my card" says nothing, and nothing happens with no address | say it is queued; hide it when it cannot go | built 2026-12-12 |
| 14 | pairing | "Scan" while connecting does nothing | off while connecting | built 2026-12-12 |
| 15 | this node's place | "Clear" with no map point does nothing | shown only with a map point | built 2026-12-12 |
| 16 | mail | "Fetch my mail" at home only says the mail comes by itself | hidden at home | built 2026-12-12 |
| 17 | mail | a fetch that gets no answer says nothing where it was pressed | say the home did not answer | built 2026-12-12 |
| 18 | the map | refresh on a node with no place re-reads silently | say why | built 2026-12-12 |

All plain.

## Choices, words and length

| | what | mend | |
|---|---|---|---|
| 19 | the home node and a scanned card shown as hexadecimal | the node's name; "Has a home node" | built 2026-12-12, the node's name in both |
| 20 | the sheet of a sent text lists all eight states and the message IDs | the current state first, the rest behind a line; IDs to Debug | built 2026-12-12: the state now with its help and what may be done, the others under "What the marks mean"; the node's name, parts and sealing kept, its position and the IDs on Debug, a received text's IDs too; the help of a taken text no longer promises that one never delivered comes back |
| 21 | the map's sheets and legend use "anchor", "demoted", "avoided", "exchanged", decibels over the noise floor | good, fair, weak; one "skipped for now" | built 2026-12-12: a legend closed by default with good, fair and weak link; demoted and banned one "Skipped for now"; "Both ways" and "Neighbours: hears N", the counts and thresholds behind the help; "anchor" kept, the word of the node's screen, the manual and the glossary |
| 22 | long help texts: role, last heard, place, anchor, phones, home, identity, a lost node | two or three sentences each | built 2026-12-12 |
| 23 | the home offer on the first screen is four sentences | one, with help | built 2026-12-12 |
| 24 | "Hears no other node yet: texts wait here" | "Hears no other node: texts wait on the phone" | already so, 2026-12-12 |
| 25 | a reaction's sheet promises the other sees it | "once it arrives" | built 2026-12-12 |
| 26 | Disconnect beside Stop looking do much the same | one of them | built 2026-12-12: one button, Disconnect while a link is up, Stop looking while the phone only looks |
| 27 | Debug shows the home node twice | once | built 2026-12-12 |
| 28 | a sleepy node is a battery on the map and a moon in its facts | one icon | built 2026-12-12 |

## The manual and the app

- The manual puts the Debug screen in the app's menu; it is at the bottom of
  Settings. Built 2026-12-12.
- The manual says a line at the top of the first screen says where you stand;
  up to six cards can sit above it. Built 2026-12-12.
- The manual's temporary card names the node used last; the app says the one
  used now (8). Built 2026-12-12: both say the one used now, or the one
  used last.
