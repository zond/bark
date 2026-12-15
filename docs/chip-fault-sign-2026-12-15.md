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
| Status | 20 bytes; all eight flag bits in use | 21: a last byte, `faults`; bit 0 the external flash did not answer at this boot; the other bits 0, ignored by a reader that does not know them |
| notifications at the default MTU | every notified value but Ask's fits 20 bytes | Status's notification there lacks `faults`; the fault holds for the boot, and the app keeps what it last read |
| link version | 3, each side's `oldest` its own | 4, each side's `oldest` its own (D188, D208) |
| a bonded phone's copy of the table | told by Service Changed when its record saw another version (D142) | the same: the record saw 3, the node is 4 |
| the app, the node's state in Settings | says nothing of the chip | one line: "Memory chip not working. No mailbox or updates on this node." |
| the app, Home | offers Set home; the node answers 0x80 | no Set home on such a node, and the line "A home needs a working memory chip." |
| the app, a restart | asked only into an image the phone committed | unchanged: such a node takes no begin, so it never holds one committed |
| the manual | no word of it | a row of the troubles table, in English, Swedish and Ukrainian |

The owner also cleared a dialog before a reboot asked of such a node.
The app asks for a reboot in one place only, Updates' "Reboot into version
…", shown once the node holds an image the phone committed; a node
without its chip refuses the begin, so the place never shows for it, and
the dialog would never be seen. It was not built. The node's own button
restarts it too; the manual's row says that a restart loses what the node
passes on.

## Built

- `docs/phone-link.md`: the table, Status's `faults`, the notification at
  the default MTU, Home's mention of the flash, the version; roadmap D309.
- `bark-link`: `Faults`, `Status::faults`, `None` in a value cut at the
  default MTU; `VERSION` 4.
- `bark-fw`: Status says the fault from `ext_flash::present()`.
- `bark-cli`: `status` prints `faults`.
- `bark-app`: `linkVersion` 4; `Status.noFlash`, null in a cut value, and
  the session keeping the last read's; the line in Settings' Node section;
  `canBeHome` false on such a node, with its line in Home; strings in three
  languages.
- `site/manual.html`, `site/sv/`, `site/uk/`: the troubles row.
