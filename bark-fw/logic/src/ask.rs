//! A request one task makes of another, and its reply: what is held
//! between the two, as plain values (the board's waits around it are in
//! `src/turn.rs`).
//!
//! The asker may give up before the reply comes, and ask again. Each
//! request therefore has a [`Mark`], which the task that takes it answers
//! under: an answer to a request given up is dropped, and never taken for
//! the reply to the next.

/// Which request an answer is to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Mark(u32);

/// One request at a time, and its reply.
pub struct Held<Q, R> {
    /// Counts each request made, given up or replied to.
    mark: u32,
    request: Option<Q>,
    reply: Option<R>,
}

impl<Q, R> Default for Held<Q, R> {
    fn default() -> Self {
        Self::new()
    }
}

impl<Q, R> Held<Q, R> {
    pub const fn new() -> Self {
        Held {
            mark: 0,
            request: None,
            reply: None,
        }
    }

    /// The asker's: `request`, in place of any before it.
    pub fn ask(&mut self, request: Q) {
        self.mark = self.mark.wrapping_add(1);
        self.request = Some(request);
        self.reply = None;
    }

    /// The asker's: the request is given up, taken or not.
    pub fn give_up(&mut self) {
        self.mark = self.mark.wrapping_add(1);
        self.request = None;
        self.reply = None;
    }

    /// The asker's: the reply, once.
    pub fn reply(&mut self) -> Option<R> {
        let reply = self.reply.take()?;
        self.mark = self.mark.wrapping_add(1);
        Some(reply)
    }

    /// Whether a request waits to be taken.
    pub fn waits(&self) -> bool {
        self.request.is_some()
    }

    /// The task's: the request that waits.
    pub fn take(&mut self) -> Option<(Mark, Q)> {
        let request = self.request.take()?;
        Some((Mark(self.mark), request))
    }

    /// The task's: a copy of the request that waits, which waits on, and
    /// its mark, to take it by ([`Held::take_marked`]) once the task has
    /// looked at it with nothing held.
    pub fn waiting(&self) -> Option<(Mark, Q)>
    where
        Q: Copy,
    {
        Some((Mark(self.mark), self.request?))
    }

    /// The task's: take the request that waits if it is the one `mark`
    /// names, not given up or asked anew since; whether it was.
    pub fn take_marked(&mut self, mark: Mark) -> bool {
        let same = mark.0 == self.mark && self.request.is_some();
        if same {
            self.request = None;
        }
        same
    }

    /// The task's: `reply` to the request taken under `mark`; whether its
    /// asker still waits for it.
    pub fn answer(&mut self, mark: Mark, reply: R) -> bool {
        let waited_for = mark.0 == self.mark && self.request.is_none() && self.reply.is_none();
        if waited_for {
            self.reply = Some(reply);
        }
        waited_for
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_taken_once_and_its_reply_read_once() {
        let mut h: Held<u8, bool> = Held::new();
        assert!(!h.waits());
        h.ask(7);
        assert!(h.waits());
        let (mark, q) = h.take().unwrap();
        assert_eq!(q, 7);
        assert!(h.take().is_none());
        assert_eq!(h.reply(), None);
        assert!(h.answer(mark, true));
        assert_eq!(h.reply(), Some(true));
        assert_eq!(h.reply(), None);
    }

    #[test]
    fn an_answer_to_a_request_given_up_is_not_the_reply_to_the_next() {
        let mut h: Held<u8, u8> = Held::new();
        h.ask(1);
        let (first, _) = h.take().unwrap();
        h.give_up();
        h.ask(2);
        assert!(!h.answer(first, 10));
        assert_eq!(h.reply(), None);
        let (second, q) = h.take().unwrap();
        assert_eq!(q, 2);
        assert!(!h.answer(first, 10));
        assert!(h.answer(second, 20));
        assert_eq!(h.reply(), Some(20));
    }

    #[test]
    fn an_answer_is_given_once() {
        let mut h: Held<u8, u8> = Held::new();
        h.ask(1);
        let (mark, _) = h.take().unwrap();
        assert!(h.answer(mark, 1));
        assert!(!h.answer(mark, 2));
        assert_eq!(h.reply(), Some(1));
        assert!(!h.answer(mark, 3));
        assert_eq!(h.reply(), None);
    }

    #[test]
    fn a_request_given_up_before_it_is_taken_is_gone() {
        let mut h: Held<u8, u8> = Held::new();
        h.ask(1);
        h.give_up();
        assert!(!h.waits());
        assert!(h.take().is_none());
    }

    #[test]
    fn a_request_looked_at_waits_on_until_taken_by_its_mark() {
        let mut h: Held<u8, u8> = Held::new();
        h.ask(4);
        let (mark, q) = h.waiting().unwrap();
        assert_eq!(q, 4);
        assert!(h.waits());
        assert!(h.take_marked(mark));
        assert!(!h.waits());
        assert!(!h.take_marked(mark));
        assert!(h.answer(mark, 0));
        assert_eq!(h.reply(), Some(0));
    }

    #[test]
    fn a_request_given_up_or_asked_anew_after_a_look_is_not_taken_by_it() {
        let mut h: Held<u8, u8> = Held::new();
        h.ask(1);
        let (looked, _) = h.waiting().unwrap();
        h.give_up();
        assert!(!h.take_marked(looked));
        h.ask(2);
        assert!(!h.take_marked(looked));
        assert!(h.waits());
        let (mark, q) = h.waiting().unwrap();
        assert_eq!(q, 2);
        assert!(h.take_marked(mark));
    }

    #[test]
    fn an_answer_before_the_request_is_taken_is_dropped() {
        let mut h: Held<u8, u8> = Held::new();
        h.ask(1);
        let (old, _) = h.take().unwrap();
        assert!(h.answer(old, 1));
        h.reply();
        // The mark moved on with the reply: the next request's is another.
        h.ask(2);
        assert!(!h.answer(old, 9));
        assert!(h.waits());
        // Nor is the waiting request's own mark answered before it is taken.
        let (now, _) = h.waiting().unwrap();
        assert!(!h.answer(now, 9));
        assert!(h.waits());
        assert_eq!(h.reply(), None);
    }
}
