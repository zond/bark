# A first message sent again: the card whole, or not sent (2026-12-20)

Roadmap D319. The user cleared it on 2026-12-20.

## What goes wrong

A first message to a contact carries its sender's card. A text's words
are measured against the card when the text is written. Send again sends
the same words, as a receiver knows a text sent again by its sender,
`sent`, part and words, and shows it once. If the card has grown since,
by a longer name or a home set, the words and the card may no longer fit
in one message.

It takes all of these at once: a first message, a delivery that failed
with "No path found" or "Recipient not found", a card changed before the
person presses Send again, and a text within a few bytes of full.

## The change

| | was | is |
|---|---|---|
| the sender, where the card fits with the words but not with the header's address | sends without the address | the same |
| the sender, where the card does not fit with the words | leaves out the node the card names, where the card has a home; then cuts the name, character by character, to nothing if it must; refuses only where that is not enough | refuses, and says why |
| the receiver, a first message with attempt above 0 whose card has a shorter name than the one held | keeps the name held | takes the card as any other |
| what the person sees | nothing; the contact may see a cut name | "Not sent: your card has changed since you wrote this, and the text no longer fits with it. Cancel it and write it again" |

Nothing on the air or on the link changes form, and no version changes:
the app sends fewer forms of a message it already sent, and a receiver
loses a rule for a form no longer sent.

## Steps

1. Specification: "Phone link", The payload, Sent again. Done.
2. App: `Messenger._seal` and `Messenger._intro` (`bark-app/lib/messenger.dart`),
   the message in English, Swedish and Ukrainian, and the test
   (`bark-app/test/notices_test.dart`). Done.
3. Review, the app's checks, and the Pixel.
