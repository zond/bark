//! What the update over the mesh does with the core's asks
//! (`bark-fw/src/update/mesh.rs`; spec "Updates over the mesh";
//! `docs/core-interface.md`, the update): whether its store can take an
//! image now, what a gather asked for becomes, and whether a gather a
//! reset left goes on.

use bark_proto::update::Image;

/// What holds the staged slot, so that the store takes no image now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Busy {
    /// A gathered image is being checked and staged in it.
    Staging,
    /// A gathered image is staged in it, to be swapped in at the reboot.
    Staged,
    /// The phone's update holds it.
    Phone,
    /// A swap is asked for: an image staged from the phone or over USB
    /// waits for the reboot.
    Swap,
}

impl Busy {
    /// As the log says it.
    pub const fn text(self) -> &'static str {
        match self {
            Busy::Staging => "an image is being staged",
            Busy::Staged => "an image is staged",
            Busy::Phone => "the phone's update holds the slot",
            Busy::Swap => "a swap is asked for",
        }
    }
}

/// What the node knows of the staged slot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Slot {
    /// An image gathered over the mesh is being checked and staged.
    pub staging: bool,
    /// One is staged.
    pub staged: bool,
    /// The phone's update holds the slot.
    pub phone: bool,
    /// The loader is asked to swap at the next boot.
    pub swap_asked: bool,
}

/// Whether the store cannot take an image now, and why. The running image
/// on trial is not among them: the update's task starts only once it is
/// kept.
pub fn busy(slot: Slot) -> Option<Busy> {
    if slot.staging {
        Some(Busy::Staging)
    } else if slot.staged {
        Some(Busy::Staged)
    } else if slot.phone {
        Some(Busy::Phone)
    } else if slot.swap_asked {
        Some(Busy::Swap)
    } else {
        None
    }
}

/// What a gather the core asks for (`Action::Gather`) becomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gather {
    /// The store can take no image now: no answer, and the core asks
    /// again at its next seek of the image.
    NotNow(Busy),
    /// The store gathers the image already: the answer once it takes
    /// pieces.
    Gathers,
    /// The store begins the image with the table that proved it.
    Begin,
    /// The table of the image is not held proven: another image was
    /// sought since. No answer.
    NotProven,
}

/// What `asked` becomes, with the slot `busy` ([`busy`]), the store
/// gathering `gathering` and the table of `proven` held proven.
pub fn gather(
    asked: Image,
    busy: Option<Busy>,
    gathering: Option<Image>,
    proven: Option<Image>,
) -> Gather {
    if let Some(b) = busy {
        Gather::NotNow(b)
    } else if gathering == Some(asked) {
        Gather::Gathers
    } else if proven == Some(asked) {
        Gather::Begin
    } else {
        Gather::NotProven
    }
}

/// What becomes of the gather a reset left in the store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    /// It goes on, told to the core once the store takes pieces.
    GoesOn,
    /// It is forgotten: its version is not above the running one.
    NotAbove,
    /// It is forgotten: its version was given up.
    GivenUp,
    /// It is forgotten: the staged slot holds another image.
    Busy(Busy),
    /// It is forgotten: the table the store kept does not prove it, or
    /// the store kept none.
    NotProven,
}

impl Kept {
    /// As the log says it, for one forgotten.
    pub const fn text(self) -> &'static str {
        match self {
            Kept::GoesOn => "goes on",
            Kept::NotAbove => "not above the running version",
            Kept::GivenUp => "given up",
            Kept::Busy(b) => b.text(),
            Kept::NotProven => "its table does not prove it",
        }
    }
}

/// Whether the gather of `image` a reset left goes on: newer than the
/// running version, not given up, the slot not `busy` ([`busy`]), and
/// its table, proven again, `proven`.
pub fn kept(image: Image, running: u32, given_up: bool, busy: Option<Busy>, proven: bool) -> Kept {
    if image.version <= running {
        Kept::NotAbove
    } else if given_up {
        Kept::GivenUp
    } else if let Some(b) = busy {
        Kept::Busy(b)
    } else if !proven {
        Kept::NotProven
    } else {
        Kept::GoesOn
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(version: u32) -> Image {
        Image {
            version,
            blocks: 39,
            last: 20,
            key: 255,
        }
    }

    #[test]
    fn a_free_slot_is_not_busy() {
        assert_eq!(busy(Slot::default()), None);
    }

    #[test]
    fn each_holder_of_the_slot_makes_it_busy() {
        let cases = [
            (
                Slot {
                    staging: true,
                    ..Slot::default()
                },
                Busy::Staging,
            ),
            (
                Slot {
                    staged: true,
                    swap_asked: true,
                    ..Slot::default()
                },
                Busy::Staged,
            ),
            (
                Slot {
                    phone: true,
                    ..Slot::default()
                },
                Busy::Phone,
            ),
            (
                Slot {
                    swap_asked: true,
                    ..Slot::default()
                },
                Busy::Swap,
            ),
        ];
        for (slot, why) in cases {
            assert_eq!(busy(slot), Some(why));
        }
    }

    #[test]
    fn a_proven_table_begins_the_store() {
        let i = image(9);
        assert_eq!(gather(i, None, None, Some(i)), Gather::Begin);
        // In place of another gather.
        assert_eq!(gather(i, None, Some(image(8)), Some(i)), Gather::Begin);
    }

    #[test]
    fn a_gather_asked_again_is_answered_from_the_store() {
        let i = image(9);
        assert_eq!(gather(i, None, Some(i), None), Gather::Gathers);
        assert_eq!(gather(i, None, Some(i), Some(i)), Gather::Gathers);
    }

    #[test]
    fn a_table_not_held_proven_is_not_answered() {
        let i = image(9);
        assert_eq!(gather(i, None, None, None), Gather::NotProven);
        assert_eq!(gather(i, None, None, Some(image(10))), Gather::NotProven);
        // Another image of the same version.
        let other = Image { key: 1, ..i };
        assert_eq!(gather(i, None, Some(other), Some(other)), Gather::NotProven);
    }

    #[test]
    fn a_busy_slot_answers_no_gather() {
        let i = image(9);
        for b in [Busy::Staging, Busy::Staged, Busy::Phone, Busy::Swap] {
            assert_eq!(gather(i, Some(b), None, Some(i)), Gather::NotNow(b));
            assert_eq!(gather(i, Some(b), Some(i), Some(i)), Gather::NotNow(b));
        }
    }

    #[test]
    fn a_kept_gather_goes_on_only_if_proven_again_and_still_wanted() {
        let i = image(9);
        let free = None;
        assert_eq!(kept(i, 8, false, free, true), Kept::GoesOn);
        assert_eq!(kept(i, 8, false, free, false), Kept::NotProven);
        assert_eq!(kept(i, 9, false, free, true), Kept::NotAbove);
        assert_eq!(kept(i, 10, false, free, true), Kept::NotAbove);
        assert_eq!(kept(i, 8, true, free, true), Kept::GivenUp);
        assert_eq!(
            kept(i, 8, false, Some(Busy::Swap), true),
            Kept::Busy(Busy::Swap)
        );
    }
}
