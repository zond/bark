# A first message sent again: the card whole, or not sent (2026-12-20)

Roadmap D319. The user cleared it on 2026-12-20.

## What goes wrong

A first message to a contact carries its sender's card. A text's words
are measured against the card when the text is written. Send again sends
the same words, as a receiver knows a text sent again by its sender,
`sent`, part and words, and shows it once. If the card has grown since,
by a longer name or a home set, the words and the card may no longer fit
in one message.

The card grows in two ways:

- by the node it names, 13 bytes of address and 4 of its time. A card
  names the node its person is at unless that is their home. So a person
  with a home who writes at home and sends again away from it has a card
  17 bytes larger, 4 more than leaving the header's address out saves.
  This is common: every part within 4 bytes of full is hit.
- by a name made longer or a home set. This is rare.

## The change

| | was | is |
|---|---|---|
| the card fits with the words but not with the header's address | sent without the address | the same |
| the card does not fit, and has a home | sent with the card less the node it names | the same |
| it still does not fit, or the card has no home | the name cut, character by character, to nothing if it must; refused only where that is not enough | refused, and the person told why |
| the receiver, a first message with attempt above 0 whose card has a shorter name than the one held | keeps the name held | takes the card as any other |
| what the person sees | nothing; the contact may see a cut name | "Not sent: your card has changed since you wrote this, and the text no longer fits with it. Write it again" |

The first plan refused in the second row too. A review showed that row
to be the common one, and that a person who had changed nothing would
have been told their card had changed. The message does not say "cancel
it": a text marked "Recipient not found" has left the node and offers no
Cancel.

Nothing on the air or on the link changes form, and no version changes:
the app sends fewer forms of a message it already sent, and a receiver
loses a rule for a form no longer sent.

## Steps

1. Specification: "Phone link", The payload, Sent again. Done.
2. App: `Messenger._seal` and `Messenger._intro` (`bark-app/lib/messenger.dart`),
   the message in English, Swedish and Ukrainian, and the test
   (`bark-app/test/notices_test.dart`). Done.
3. Review, the app's checks, and the Pixel.
