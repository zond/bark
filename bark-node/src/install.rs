//! The reboot into an image gathered over the mesh and staged
//! (spec "Updates over the mesh", the install): after each step of its
//! driver the node's loop looks at what it is doing and tells its core how
//! near the reboot is. While power allows a swap the node is about to
//! reboot; it waits once for its phones, then closes, and reboots once
//! its core has closed and its mailbox's write under way is done. A
//! reboot a phone asked for closes at once, and needs power only for a
//! swap (spec "Phone link", Updates).
//!
//! This module holds the rule and the state the loop keeps for it.

use bark_proto::Reboot;

/// The longest the reboot waits for the mailbox's write under way, ms,
/// counted from the close, within the radio's wait: the six ops its queue
/// holds (`bark_app_layer::flash_ring::OPS`), each a sector erase's 12 ms
/// (`ext_flash::ERASE_MAX_US`). A message whose write a reset cut stays in
/// the core's inbox and is placed again after the reboot; one written
/// and not yet confirmed to the core would be written twice.
pub const WRITE_WAIT_MS: u64 = 6 * 12;

/// The longest the reboot waits for an exchange with a phone half done,
/// ms, counted from the moment the node is about to reboot: the ATT and
/// Security Manager timeouts, 30 s each (Bluetooth Core Vol 3 Part F
/// §3.3.3, Part H §3.4). Counted once, so that a phone that writes without
/// pause cannot hold the reboot back.
pub const EXCHANGE_WAIT_MS: u64 = 30_000;

/// What the node's phone links are doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Links {
    /// No phone is linked.
    None,
    /// Linked, and nothing is half done.
    Idle,
    /// A transfer is mid-way on one: a request written and not yet
    /// answered, a notification not yet sent, or a pairing.
    MidWay,
}

/// What the node is doing as a step ends.
#[derive(Clone, Copy, Debug)]
pub struct Seen {
    /// What its phone links are doing.
    pub links: Links,
    /// Its mailbox has writes queued, or a message placed in it that is
    /// not yet confirmed to the core.
    pub writing: bool,
    /// Its power allows the reboot: one that swaps an image in on USB or
    /// on a battery above the low level, one into the image it runs on any.
    pub power_allows: bool,
    /// Its core, closing, may reset (`bark_proto::Node::closed`).
    pub closed: bool,
    /// A phone asked for the reboot and was answered: there is no phone
    /// to wait for, as the node ends every link before it resets.
    pub asked: bool,
}

/// The version the status says the node is about to install: the one
/// staged, while power allows the swap.
pub fn installing(staged: Option<u32>, swap_allowed: bool) -> Option<u32> {
    staged.filter(|_| swap_allowed)
}

/// Whether the reboot a phone asked for is dropped: the power for its swap
/// went after the answer, so that no ask outlives the step that cannot
/// take it; the phone is told when it links again.
pub fn drops_ask(seen: Seen) -> bool {
    seen.asked && !seen.power_allows
}

/// Whether a phone holds the close back, `waited_ms` from the moment the
/// node was about to reboot. A standing link does not: else a home node
/// whose paired phone stays in reach would never install.
pub fn waits_for(seen: Seen, waited_ms: u64) -> bool {
    seen.links == Links::MidWay && waited_ms < EXCHANGE_WAIT_MS
}

/// What a step is to do about the install.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The step of the reboot its core is to take: `Off` with nothing
    /// staged, so that a close whose reboot was dropped opens again.
    pub step: Reboot,
    /// Reboot into the staged image now.
    pub reboot: bool,
}

/// The loop's state for the install, kept from step to step: since when
/// the node has been about to reboot, since when it has been closing, and
/// the step last put in the core's requests with the step the core then
/// took. `T` is the loop's instant.
#[derive(Clone, Copy, Debug)]
pub struct Install<T> {
    since: Option<T>,
    closing: Option<T>,
    asked: Option<(Reboot, Reboot)>,
}

impl<T: Copy> Default for Install<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Copy> Install<T> {
    /// At boot: not about to reboot.
    pub const fn new() -> Self {
        Install {
            since: None,
            closing: None,
            asked: None,
        }
    }

    /// The plan for a step that ends at `now` with `seen`, `staged` the
    /// version whose swap is asked for; `elapsed_ms(now, since)` counts
    /// ms. The wait for a phone counts from the first such step, and once
    /// closed the node stays closed: an exchange a phone begins then is
    /// cut by the reset. The wait for the mailbox counts from the close.
    /// Power that stops allowing the swap opens it again.
    pub fn plan(
        &mut self,
        staged: Option<u32>,
        seen: Seen,
        now: T,
        elapsed_ms: impl Fn(T, T) -> u64,
    ) -> Plan {
        if staged.is_none() || !seen.power_allows {
            self.since = None;
            self.closing = None;
            return Plan {
                step: Reboot::Off,
                reboot: false,
            };
        }
        let since = *self.since.get_or_insert(now);
        if self.closing.is_none() && (seen.asked || !waits_for(seen, elapsed_ms(now, since))) {
            self.closing = Some(now);
        }
        let Some(closing) = self.closing else {
            return Plan {
                step: Reboot::Soon,
                reboot: false,
            };
        };
        let written = !seen.writing || elapsed_ms(now, closing) >= WRITE_WAIT_MS;
        Plan {
            step: Reboot::Closing,
            reboot: seen.closed && written,
        }
    }
}

impl<T> Install<T> {
    /// The step to ask the core for, `want`, while it takes `now`: none
    /// once it takes `want`, nor while the same ask waits in the requests
    /// with the core where it was; else `want`, so that an ask lost to
    /// full requests, or overtaken by another, as a phone's close taken
    /// after a dropped reboot's `Off`, is asked again, and no copies pile
    /// up between the driver's reads of the requests.
    pub fn ask(&mut self, want: Reboot, now: Reboot) -> Option<Reboot> {
        if want == now {
            self.asked = None;
            return None;
        }
        (self.asked != Some((want, now))).then_some(want)
    }

    /// The ask [`Install::ask`] gave went into the requests, the core
    /// taking `now`.
    pub fn asked(&mut self, want: Reboot, now: Reboot) {
        self.asked = Some((want, now));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen() -> Seen {
        Seen {
            links: Links::None,
            writing: false,
            power_allows: true,
            closed: true,
            asked: false,
        }
    }

    fn ms(now: u64, since: u64) -> u64 {
        now - since
    }

    fn plan(i: &mut Install<u64>, s: Seen, now: u64) -> Plan {
        i.plan(Some(9), s, now, ms)
    }

    fn step(i: &mut Install<u64>, s: Seen, now: u64) -> Reboot {
        plan(i, s, now).step
    }

    /// The write bound is the mailbox's queue at the flash's longest op.
    #[test]
    fn the_write_bound_is_a_full_queue_of_erases() {
        let erase_ms = u64::from(bark_image::ext_flash::ERASE_MAX_US) / 1000;
        assert_eq!(WRITE_WAIT_MS % erase_ms, 0);
        assert_eq!(WRITE_WAIT_MS / erase_ms, 6);
    }

    #[test]
    fn nothing_staged_asks_nothing() {
        let mut i = Install::new();
        let p = i.plan(None, seen(), 0, ms);
        assert_eq!(
            p,
            Plan {
                step: Reboot::Off,
                reboot: false
            }
        );
    }

    /// With nothing under way, or a link standing idle, the node closes
    /// at once and reboots once its core has closed.
    #[test]
    fn a_quiet_moment_closes_at_once() {
        for links in [Links::None, Links::Idle] {
            let s = Seen { links, ..seen() };
            let mut i = Install::new();
            assert_eq!(
                plan(&mut i, s, 0),
                Plan {
                    step: Reboot::Closing,
                    reboot: true
                }
            );
            let mut i = Install::new();
            let open = Seen { closed: false, ..s };
            assert_eq!(
                plan(&mut i, open, 0),
                Plan {
                    step: Reboot::Closing,
                    reboot: false
                }
            );
        }
    }

    /// An exchange half done holds the close back within its wait,
    /// counted from the first step about to reboot; a write does not.
    #[test]
    fn an_exchange_is_waited_for_within_its_bound() {
        let busy = Seen {
            links: Links::MidWay,
            ..seen()
        };
        let mut i = Install::new();
        assert_eq!(
            plan(&mut i, busy, 100),
            Plan {
                step: Reboot::Soon,
                reboot: false
            }
        );
        assert_eq!(step(&mut i, busy, 100 + EXCHANGE_WAIT_MS - 1), Reboot::Soon);
        assert_eq!(
            plan(&mut i, busy, 100 + EXCHANGE_WAIT_MS),
            Plan {
                step: Reboot::Closing,
                reboot: true
            }
        );
        let writing = Seen {
            writing: true,
            ..seen()
        };
        assert_eq!(step(&mut Install::new(), writing, 0), Reboot::Closing);
    }

    /// A reboot a phone asked for closes at once, whatever another phone
    /// has half done (spec "Phone link", Updates).
    #[test]
    fn a_phones_reboot_closes_at_once() {
        let asked = Seen {
            links: Links::MidWay,
            closed: false,
            asked: true,
            ..seen()
        };
        let mut i = Install::new();
        assert_eq!(step(&mut i, asked, 0), Reboot::Closing);
        let closed = Seen {
            closed: true,
            ..asked
        };
        assert!(plan(&mut i, closed, 1).reboot);
    }

    /// Closed, the reboot waits for the mailbox's write under way, and its
    /// message confirmed, at most its bound from the close.
    #[test]
    fn closed_the_reboot_waits_for_the_write_under_way() {
        let mut i = Install::new();
        let writing = Seen {
            writing: true,
            ..seen()
        };
        let open = Seen {
            closed: false,
            ..writing
        };
        assert_eq!(step(&mut i, open, 100), Reboot::Closing);
        assert!(!plan(&mut i, writing, 110).reboot);
        assert!(!plan(&mut i, writing, 100 + WRITE_WAIT_MS - 1).reboot);
        assert!(plan(&mut i, seen(), 100 + WRITE_WAIT_MS - 1).reboot, "done");
        assert!(plan(&mut i, writing, 100 + WRITE_WAIT_MS).reboot, "cut");
        // The core's own wait stands past the mailbox's.
        assert!(!plan(&mut i, open, 100 + WRITE_WAIT_MS).reboot);
    }

    /// The waits are counted once: a phone that keeps an exchange half
    /// done, or the core's work between them, begins neither again.
    #[test]
    fn the_waits_are_counted_once() {
        let mut i = Install::new();
        let mid_way = Seen {
            links: Links::MidWay,
            closed: false,
            ..seen()
        };
        let idle_open = Seen {
            links: Links::Idle,
            closed: false,
            ..seen()
        };
        let mut now = 0;
        // Each step a DATA taken and an ACK owed (the core not closed),
        // the phone writing between.
        while now < EXCHANGE_WAIT_MS {
            assert_eq!(step(&mut i, mid_way, now), Reboot::Soon);
            now += 50;
        }
        assert_eq!(step(&mut i, mid_way, now), Reboot::Closing);
        assert_eq!(step(&mut i, idle_open, now + 1), Reboot::Closing);
    }

    /// Once closed it stays closed: an exchange a phone begins in the
    /// last moment is cut by the reset.
    #[test]
    fn closed_it_stays_closed() {
        let mut i = Install::new();
        let open = Seen {
            closed: false,
            ..seen()
        };
        assert_eq!(step(&mut i, open, 0), Reboot::Closing);
        let busy = Seen {
            links: Links::MidWay,
            ..seen()
        };
        assert_eq!(
            plan(&mut i, busy, 10),
            Plan {
                step: Reboot::Closing,
                reboot: true
            }
        );
    }

    /// Power that stops allowing the swap opens the node, and the next
    /// time it allows one the waits are counted again from then.
    #[test]
    fn power_that_stops_allowing_the_swap_opens_the_node() {
        let mut i = Install::new();
        let busy = Seen {
            links: Links::MidWay,
            ..seen()
        };
        assert_eq!(step(&mut i, seen(), 0), Reboot::Closing);
        let low = Seen {
            power_allows: false,
            ..seen()
        };
        assert_eq!(
            plan(&mut i, low, 10),
            Plan {
                step: Reboot::Off,
                reboot: false
            }
        );
        assert_eq!(step(&mut i, busy, 1000), Reboot::Soon);
        let end = 1000 + EXCHANGE_WAIT_MS;
        assert_eq!(step(&mut i, busy, end - 1), Reboot::Soon);
        assert_eq!(step(&mut i, busy, end), Reboot::Closing);
    }

    /// A phone's reboot whose swap the power no longer allows is dropped;
    /// one into the image running needs no power for a swap, and the
    /// mesh's waits for it.
    #[test]
    fn a_phones_reboot_the_power_cannot_take_is_dropped() {
        let low = Seen {
            power_allows: false,
            asked: true,
            ..seen()
        };
        assert!(drops_ask(low));
        assert!(!drops_ask(Seen {
            asked: false,
            ..low
        }));
        assert!(!drops_ask(Seen {
            power_allows: true,
            ..low
        }));
    }

    #[test]
    fn the_version_installing_is_told_while_power_allows() {
        assert_eq!(installing(Some(9), true), Some(9));
        assert_eq!(installing(Some(9), false), None);
        assert_eq!(installing(None, true), None);
    }

    /// A step is asked at every step until the core takes it, so that
    /// none lost or overtaken leaves the core where it should not be.
    #[test]
    fn a_step_is_asked_once_until_the_core_takes_it() {
        use Reboot::{Closing, Off, Soon};
        let mut i = Install::<u64>::new();
        assert_eq!(i.ask(Soon, Off), Some(Soon));
        // Not in the requests, as they were full: asked again.
        assert_eq!(i.ask(Soon, Off), Some(Soon));
        i.asked(Soon, Off);
        // In the requests, the core not yet moved: no copy.
        for _ in 0..5 {
            assert_eq!(i.ask(Soon, Off), None);
        }
        assert_eq!(i.ask(Soon, Soon), None);
        assert_eq!(i.ask(Off, Closing), Some(Off));
    }

    /// A phone's reboot dropped while the core closed: the next steps,
    /// with nothing staged, ask for `Off` until the core is open, though
    /// the first ask was lost and a close queued by the phone's link was
    /// taken after it.
    #[test]
    fn a_dropped_reboot_opens_the_core_again() {
        use Reboot::{Closing, Off};
        let mut i = Install::new();
        let asked = Seen {
            asked: true,
            closed: false,
            ..seen()
        };
        assert_eq!(step(&mut i, asked, 0), Closing);
        let low = Seen {
            power_allows: false,
            ..asked
        };
        assert!(drops_ask(low));
        // The step that drops it still sees the version: `Off`, lost.
        let want = step(&mut i, low, 1);
        assert_eq!(i.ask(want, Closing), Some(Off));
        // Nothing staged since: `Off` again while the core is closing.
        let open = Seen {
            asked: false,
            ..low
        };
        let p = i.plan(None, open, 2, ms);
        assert_eq!(i.ask(p.step, Closing), Some(Off));
        assert!(!p.reboot);
        // In the requests behind the phone's close, which the core takes
        // first: once open, then closing again, it is asked anew.
        i.asked(Off, Closing);
        let want = i.plan(None, open, 3, ms).step;
        assert_eq!(i.ask(want, Closing), None);
        let want = i.plan(None, open, 4, ms).step;
        assert_eq!(i.ask(want, Off), None);
        let want = i.plan(None, open, 5, ms).step;
        assert_eq!(i.ask(want, Closing), Some(Off));
        i.asked(Off, Closing);
        let want = i.plan(None, seen(), 6, ms).step;
        assert_eq!(i.ask(want, Off), None);
    }
}
