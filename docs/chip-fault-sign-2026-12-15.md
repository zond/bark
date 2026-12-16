# A node tells its phone its flash chip is missing (2026-12-15)

**Status:** built 2026-12-16, not yet tried on a board or a phone; roadmap D309, widened by D311 the same day (below).

A node whose external flash did not answer at boot (roadmap D303) runs on
as a relay, but has no mailbox, takes no update, and loses at its next
reset the messages it holds and what else it would keep across it. The
phone saw only the effects: the node was nobody's home and refused to be
one, and a begin of an update was refused "7, flash".

## The change

| | how it is | how it will be |
|---|---|---|
| Node | 13 bytes: version, oldest, ID, image, room | 14: a last byte, `faults`; bit 0 the external flash did not answer at this boot; the other bits 0, ignored by a reader that does not know them |
| Status | 20 bytes, notified, filling the default MTU's 20 (D119) | unchanged |
| link version | 3, each side's `oldest` its own | 4, each side's `oldest` its own (D188, D208) |
| a bonded phone's copy of the table | told by Service Changed when its record saw another version (D142) | the same: the record saw 3, the node is 4 |
| the app, the node's state in Settings | says nothing of the chip | one line: "Memory chip not working. No mailbox or updates on this node." |
| the app, Home | offers Set home; the node answers 0x80 | no Set home on such a node, and the line "A home needs a working memory chip." |
| the app, a restart | asked only into an image the phone committed | unchanged, and no warning: such a node takes no begin, so it never holds an image committed |
| the manual | no word of it | a row of the troubles table, in English, Swedish and Ukrainian, which says a restart loses the messages the node passes on |

The fault holds for the node's boot, and a link ends at a reset, so Node,
read once as the phone connects, carries it, and nothing is notified.
Status could not: its notification fills the 20 bytes the default MTU
carries, and its eight flag bits are in use.

The app asks a node to reboot in one place only, Updates' "Reboot into
version …", shown once the node holds an image the phone committed. A
node without its chip refuses the begin, so that place never shows for
it, and a warning there would never be seen. The node's own button
restarts it too; the manual's row says what that loses.

## Built

- `docs/phone-link.md`: Node's `faults` in the table and its paragraph,
  Home's mention of the flash, the version; roadmap D309.
- `bark-link`: `Faults`, `Node::faults`; `VERSION` 4.
- `bark-fw`: Node says the fault from `ext_flash::present()`
  (`src/ble/values.rs`, `node_now`).
- `bark-cli`: `node` prints `faults`.
- `bark-app`: `linkVersion` 4; `NodeInfo.noFlash`; the line in Settings'
  Node section; `canBeHome` false on such a node, with its line in Home,
  for a guest's reading too; strings in three languages.
- `site/manual.html`, `site/sv/`, `site/uk/`: the troubles row.

## A flash that fails while running (2026-12-16)

Roadmap D311, revising D309; cleared by the owner 2026-12-16. Found by
`docs/inbox-keeps-2026-12-15.md`, "Known and left".

A flash that answered at boot may fail a write of the mailbox's ring
later. The mailbox then stops, the node takes no more messages and reads
as nobody's home (D307), while Node's bit 0 stayed clear. To the person's
phones that read as a home removed: the app told a phone that was alone
in its person's records that the home no longer kept their mail and to
set it again, which the node refused; it wrote the key again, silently
and refused, from another phone of the person that held the home.

| | how it is | how it will be |
|---|---|---|
| Node's `faults` bit 0 | the external flash did not answer at this boot | the external flash does not work: it did not answer at boot, or an item of the ring was not written since; set from `!mailbox::takes()`, which holds both |
| the air, Node's place, the table of characteristics | | unchanged |
| link version | 4 | 4: the table did not change ("Versions before the first deployment" in `AGENTS.md`; spec "Versions", Changes to the table). The bit's meaning widens, which the spec's rule for a field's meaning would meet with a new service UUID; before the first deployment no older app is out, and an older reader of the bit would still say what is true, that the node has no mailbox |
| a phone linked as the ring fails | learns nothing; at a change of its records reads Home not its own and says the home was removed | learns the fault when the app reads Node again, at a change of what Phones lists or at its next link; Node is not notified (below) |
| the app, Home not the person's on a node whose bit is set | the home called removed, or the key written again | neither: the app reads Home before Node again, and Node again after a Home that is not the person's as it links, so a flash that fails between the reads is not taken for a removal |
| the app, Settings, Home, on the person's home whose bit is set | no word | "A home needs a working memory chip.", the reason Set home already gives on other nodes |

**What carries it to a linked phone.** Nothing the node sends moves at
the moment its ring fails. Status's `phones` moves with what Phones
lists, which keeps the records' keys, so moving it would say a change
that did not happen; Status has no byte to spare (D119). Notifying Node
would change the table, and with it the link version, and is left to the
owner. Until then a linked phone learns at the next change of the
records or at its next link; meanwhile it does not call the home
removed, as it says so only after reading Node again.

Built 2026-12-16:

- `docs/phone-link.md`: Node's `faults` and its paragraph; Settings,
  Home; roadmap D311.
- `bark-link`: `Faults::flash_fails`, renamed from `no_flash`.
- `bark-fw`: Node says the fault from `mailbox::takes()`
  (`src/ble/values.rs`, `node_now`).
- `bark-cli`: `node` prints `flash_fails`.
- `bark-app`: `NodeInfo.flashFails`; `NodeAdmin.keepHome` writes no key
  to such a node and tells no removal, reading Node again after a Home
  not the person's; `_phonesLoop` reads Home, then Node; Settings' Home
  shows its reason on the person's home too. The fake node answers Home
  as such a node does.
- `bark-app`, leaving: `Mailbox._takeUp` keeps the record of a home
  left when its Home reads not the person's on a node whose flash fails,
  reading Node again as `keepHome` does: the node keeps the key, and a
  leave is taken up once it boots with a flash that works.
- `docs/phone-link.md` and `bark-app/README.md`: no update is certain for
  a flash absent at boot, and the likely end for a ring that failed
  since, as a write that fails refuses its stage.
