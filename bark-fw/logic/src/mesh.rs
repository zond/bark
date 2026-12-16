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
    /// The phone's update holds it.
    Phone,
    /// A swap is asked for: an image staged from the phone, over USB or
    /// from the mesh waits for the reboot. A gathered image staged asks
    /// for it as its staging ends.
    Swap,
}

impl Busy {
    /// As the log says it.
    pub const fn text(self) -> &'static str {
        match self {
            Busy::Staging => "an image is being staged",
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
    /// The store gathers the image already: answered from the store.
    Gathers,
    /// The store gathers a newer image: no answer. The core asks only for
    /// an image above the one it gathers, and is told of the store's as
    /// it begins, the one a reset left before the task takes any ask, so
    /// this answers only a stale ask.
    Older,
    /// The store begins the image with the table that proved, in place
    /// of the older one it gathered, and the core is told at once.
    Begin,
    /// The table of the image is not held proven: another image was
    /// sought since, or the store began it and let it go. No answer.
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
    } else if gathering.is_some_and(|g| g.version > asked.version) {
        Gather::Older
    } else if proven == Some(asked) {
        Gather::Begin
    } else {
        Gather::NotProven
    }
}

/// What becomes of the gather a reset left in the store, before its
/// table is proven again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    /// It goes on if the table the store kept proves it again.
    Prove,
    /// It is forgotten: its version is not above the running one.
    NotAbove,
    /// It is forgotten: its version was given up.
    GivenUp,
    /// It is forgotten: the staged slot holds another image.
    Busy(Busy),
}

impl Kept {
    /// As the log says it, for one forgotten.
    pub const fn text(self) -> &'static str {
        match self {
            Kept::Prove => "to be proven",
            Kept::NotAbove => "not above the running version",
            Kept::GivenUp => "given up",
            Kept::Busy(b) => b.text(),
        }
    }
}

/// Whether the gather of `image` a reset left may go on, by the checks
/// that cost nothing: newer than the running version, not given up, and
/// the slot not `busy`. The signature's check comes after.
pub fn kept(image: Image, running: u32, given_up: bool, busy: Option<Busy>) -> Kept {
    if image.version <= running {
        Kept::NotAbove
    } else if given_up {
        Kept::GivenUp
    } else if let Some(b) = busy {
        Kept::Busy(b)
    } else {
        Kept::Prove
    }
}

/// Why a whole image gathered was not staged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unstaged {
    /// A verdict on the image: its header, version, signature, hash or
    /// table is wrong, or it does not fit the slot.
    Image,
    /// The flash failed, reading the image's header or as it was staged:
    /// the image may be right.
    Flash,
    /// The node's state cut the staging short, a swap asked meanwhile or
    /// the power: the image may be right.
    Node,
}

impl Unstaged {
    /// Whether the version is given up, and the core told it is rejected:
    /// only on a verdict on the image. Otherwise the gather stays whole in
    /// the store and is staged again.
    pub fn gives_up(self) -> bool {
        self == Unstaged::Image
    }
}

/// Doublings of [`STAGING_AGAIN_S`] after which the wait grows no more:
/// `2^15` minutes is 22.8 days.
const DOUBLINGS: u8 = 15;

/// The first wait before a staging cut short is tried again: a minute.
pub const STAGING_AGAIN_S: u32 = 60;

/// How long a whole image waits before its staging is tried again, after
/// `failed` stagings of it that the flash or the node's state cut short:
/// a minute, then twice as long after each. Each try hashes the image for
/// some 6 s, and one cut short after the hash may have erased the record
/// page of the internal flash, rated for 10 000 erases (nRF52840 Product
/// Specification, NVMC, endurance), so a fault that stays costs ever
/// less; a reboot starts again from a minute.
pub fn staging_again_s(failed: u8) -> u32 {
    let doublings = failed.saturating_sub(1).min(DOUBLINGS);
    STAGING_AGAIN_S << doublings
}

/// How long a gather whose staging the loader refused at this boot waits
/// before it is staged again, s: the loader's own longest spacing of its
/// tries, 21.3 h ([`bark_image::kept::SPREAD_S`]). A refusal for the
/// external flash, which fails again at once, would otherwise bring a
/// staging and a reboot every minute or so for ever: each try erases the
/// record page once and the state page twice, the request and the
/// refusal, so the state page's 10 000 erases (nRF52840 Product
/// Specification, NVMC, endurance) would last days; at this spacing, 12
/// years. A refusal for the image's header or hash is the same wait: the
/// node does not tell them apart from a flash that misread. `None` at a
/// boot with no refusal.
pub fn refused_wait_s(refused: bool) -> Option<u32> {
    refused.then_some(bark_image::kept::SPREAD_S)
}

/// The wait before the store, its flash failing, is stepped again, s,
/// after `failures` failed steps with no outcome between: a second, then
/// twice as long after each, up to [`bark_image::kept::SPREAD_S`],
/// 21.3 h. A failed step costs at most one erase or program of the
/// external flash, which its read back found wrong; so a sector that
/// will not erase is erased some 17 times in its first day and then
/// about once a day, some 430 times a year, against the chip's 100 000
/// cycles (ZD25WQ16B datasheet, Features), where a try every second spent
/// them in a day.
pub fn store_again_s(failures: u32) -> u32 {
    let doublings = failures.saturating_sub(1).min(31);
    (1u64 << doublings).min(u64::from(bark_image::kept::SPREAD_S)) as u32
}

/// The table the core seeks (`Action::Seek`), as the driver keeps it
/// beside its pieces: the image sought, whether its table proved it, and
/// whether its seek is yet to be logged. Its pieces are kept while the
/// same image is sought again, and a table that proved stays proven,
/// until another image is sought or the store begins this one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seek {
    image: Option<Image>,
    proven: bool,
    unlogged: bool,
}

impl Seek {
    /// Nothing sought.
    pub const NONE: Seek = Seek {
        image: None,
        proven: false,
        unlogged: false,
    };

    /// The core seeks `image`: whether the pieces kept are another
    /// image's, to be dropped.
    pub fn sought(&mut self, image: Image) -> bool {
        let other = self.image != Some(image);
        if other {
            self.image = Some(image);
            self.proven = false;
        }
        self.unlogged = true;
        other
    }

    /// The image whose table's pieces are kept, if one is sought.
    pub fn image(&self) -> Option<Image> {
        self.image
    }

    /// Its table was checked, `ok` if it proved the image.
    pub fn checked(&mut self, ok: bool) {
        self.proven = self.image.is_some() && ok;
    }

    /// The image whose table is held proven.
    pub fn proven(&self) -> Option<Image> {
        self.image.filter(|_| self.proven)
    }

    /// The store begins the image with its table: none is sought.
    pub fn begun(&mut self) {
        *self = Seek::NONE;
    }

    /// The image sought, once after each seek of it, for the log.
    pub fn unlogged(&mut self) -> Option<Image> {
        match core::mem::take(&mut self.unlogged) {
            true => self.image,
            false => None,
        }
    }

    /// What the 10 s line shows of it beside the image the store gathers:
    /// the image sought and whether its table proved, unless it is the
    /// one gathered.
    pub fn shown(&self, gathering: Option<Image>) -> Option<(Image, bool)> {
        self.image
            .filter(|&i| Some(i) != gathering)
            .map(|i| (i, self.proven))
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
                    swap_asked: true,
                    ..Slot::default()
                },
                Busy::Staging,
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
        // In place of an older gather.
        assert_eq!(gather(i, None, Some(image(8)), Some(i)), Gather::Begin);
    }

    #[test]
    fn a_gather_asked_again_is_answered_from_the_store() {
        let i = image(9);
        assert_eq!(gather(i, None, Some(i), None), Gather::Gathers);
        assert_eq!(gather(i, None, Some(i), Some(i)), Gather::Gathers);
    }

    /// A stale ask for an older image leaves the newer gather as it is,
    /// told or not.
    #[test]
    fn an_older_image_asked_does_not_replace_a_newer_gather() {
        let older = image(8);
        assert_eq!(
            gather(older, None, Some(image(9)), Some(older)),
            Gather::Older
        );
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
        for b in [Busy::Staging, Busy::Phone, Busy::Swap] {
            assert_eq!(gather(i, Some(b), None, Some(i)), Gather::NotNow(b));
            assert_eq!(gather(i, Some(b), Some(i), Some(i)), Gather::NotNow(b));
        }
    }

    #[test]
    fn a_kept_gather_is_proven_only_if_still_wanted() {
        let i = image(9);
        assert_eq!(kept(i, 8, false, None), Kept::Prove);
        assert_eq!(kept(i, 9, false, None), Kept::NotAbove);
        assert_eq!(kept(i, 10, false, None), Kept::NotAbove);
        assert_eq!(kept(i, 8, true, None), Kept::GivenUp);
        assert_eq!(kept(i, 8, false, Some(Busy::Swap)), Kept::Busy(Busy::Swap));
    }

    #[test]
    fn only_a_verdict_on_the_image_gives_it_up() {
        assert!(Unstaged::Image.gives_up());
        assert!(!Unstaged::Flash.gives_up());
        assert!(!Unstaged::Node.gives_up());
    }

    /// A boot the loader refused at waits a day's spacing before staging
    /// the gather again; any other boot does not wait.
    #[test]
    fn a_refused_staging_waits_the_loaders_spacing() {
        assert_eq!(refused_wait_s(true), Some(76_800));
        assert_eq!(refused_wait_s(false), None);
    }

    #[test]
    fn a_failing_store_is_stepped_ever_further_apart() {
        assert_eq!(store_again_s(0), 1);
        assert_eq!(store_again_s(1), 1);
        assert_eq!(store_again_s(2), 2);
        assert_eq!(store_again_s(17), 65_536);
        assert_eq!(store_again_s(18), 76_800);
        assert_eq!(store_again_s(u32::MAX), 76_800, "no overflow");
        // Tries in a year of a store that never steps again.
        let (mut t, mut n) = (0u64, 0);
        while t < 365 * 86_400 {
            n += 1;
            t += u64::from(store_again_s(n));
        }
        assert!((400..440).contains(&n), "{n}");
    }

    #[test]
    fn a_staging_cut_short_waits_twice_as_long_each_time() {
        assert_eq!(staging_again_s(1), 60);
        assert_eq!(staging_again_s(2), 120);
        assert_eq!(staging_again_s(3), 240);
        assert_eq!(staging_again_s(16), 60 << 15);
        assert_eq!(staging_again_s(u8::MAX), 60 << 15, "no overflow");
    }

    #[test]
    fn the_same_image_sought_again_keeps_its_pieces() {
        let mut s = Seek::NONE;
        assert_eq!(s.image(), None);
        assert!(s.sought(image(9)));
        assert!(!s.sought(image(9)));
        assert_eq!(s.image(), Some(image(9)));
    }

    #[test]
    fn another_image_sought_drops_the_pieces_and_the_proof() {
        let mut s = Seek::NONE;
        s.sought(image(9));
        s.checked(true);
        assert_eq!(s.proven(), Some(image(9)));
        assert!(s.sought(image(10)));
        assert_eq!(s.proven(), None);
        // The same version under another key is another image.
        assert!(s.sought(Image {
            key: 1,
            ..image(10)
        }));
    }

    #[test]
    fn a_proof_sticks_until_the_store_begins_the_image() {
        let mut s = Seek::NONE;
        s.sought(image(9));
        assert_eq!(s.proven(), None);
        s.checked(false);
        assert_eq!(s.proven(), None);
        s.checked(true);
        // Sought again, as the core does a lease later, it stays proven.
        s.sought(image(9));
        assert_eq!(s.proven(), Some(image(9)));
        s.begun();
        assert_eq!(s.proven(), None);
        assert_eq!(s.image(), None);
        // Nothing sought proves nothing.
        s.checked(true);
        assert_eq!(s.proven(), None);
    }

    #[test]
    fn each_seek_is_logged_once() {
        let mut s = Seek::NONE;
        assert_eq!(s.unlogged(), None);
        s.sought(image(9));
        assert_eq!(s.unlogged(), Some(image(9)));
        assert_eq!(s.unlogged(), None);
        s.sought(image(9));
        assert_eq!(s.unlogged(), Some(image(9)));
    }

    #[test]
    fn the_line_shows_an_image_sought_but_not_the_one_gathered() {
        let mut s = Seek::NONE;
        assert_eq!(s.shown(None), None);
        s.sought(image(9));
        assert_eq!(s.shown(None), Some((image(9), false)));
        assert_eq!(s.shown(Some(image(8))), Some((image(9), false)));
        assert_eq!(s.shown(Some(image(9))), None);
        s.checked(true);
        assert_eq!(s.shown(None), Some((image(9), true)));
        s.begun();
        assert_eq!(s.shown(None), None);
    }
}
