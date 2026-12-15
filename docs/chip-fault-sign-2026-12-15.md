# A node tells its phone its flash chip is missing (2026-12-15)

**Status:** built on the branch `chip-sign`, not yet on the boards; roadmap D309.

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
