//! Multi-frame voting: a message stays up for 1-2 seconds, so it is read
//! several times. Readings of one message are grouped and the most common
//! text wins, which irons out a misread frame.

use std::time::Duration;

use crate::{read::Reading, text};

/// Readings at least this similar belong to the same message.
const SAME_MESSAGE: f32 = 0.6;
/// A message counts as gone after this long without a reading of it.
const GONE_AFTER: Duration = Duration::from_millis(600);
/// Real messages stay up for a second or more; anything shorter is a
/// misread caught while a message fades in or out.
const SHOWN_AT_LEAST: Duration = Duration::from_millis(200);

#[derive(Clone, Debug, PartialEq)]
pub struct Voted {
    pub text: String,
    /// How many frames agreed on this text, out of `frames`.
    pub votes: u32,
    pub frames: u32,
    /// When the message was first read.
    pub time: Duration,
    /// A settled (middle) frame where the winning text was read, for crisp
    /// evidence crops rather than mid-slide-in first frames.
    pub best_time: Duration,
    /// When the message was last read.
    pub last_time: Duration,
    /// Distinct candidate texts seen in this group, most-voted first.
    pub candidates: Vec<String>,
}

/// Two readings show the same message when they are close, or when one is a
/// piece of the other (a message caught as it fades in or out).
fn same_message(a: &str, b: &str) -> bool {
    if text::similarity(a, b) >= SAME_MESSAGE {
        return true;
    }
    let (a, b) = (text::normalize(a), text::normalize(b));
    let (short, long) = if a.len() <= b.len() {
        (&a, &b)
    } else {
        (&b, &a)
    };
    short.chars().count() >= 6 && long.contains(short.as_str())
}

#[derive(Default)]
pub struct MessageVoter {
    group: Vec<(Duration, Reading)>,
    first: Duration,
    last: Duration,
}

impl MessageVoter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds one frame's message reading (or none). Returns a message once
    /// it has finished showing.
    pub fn push(&mut self, time: Duration, reading: Option<&Reading>) -> Option<Voted> {
        match reading {
            Some(r) => {
                let same = self
                    .group
                    .last()
                    .is_some_and(|(_, prev)| same_message(&prev.text, &r.text));
                let done = if same || self.group.is_empty() {
                    None
                } else {
                    self.finish()
                };
                if self.group.is_empty() {
                    self.first = time;
                }
                self.group.push((time, r.clone()));
                self.last = time;
                done
            }
            None if !self.group.is_empty() && time.saturating_sub(self.last) >= GONE_AFTER => {
                self.finish()
            }
            None => None,
        }
    }

    /// Ends the current message, at the end of a recording or before a screen transition.
    pub fn flush(&mut self) -> Option<Voted> {
        self.finish()
    }

    fn finish(&mut self) -> Option<Voted> {
        let group = std::mem::take(&mut self.group);
        let frames = group.len() as u32;
        if self.last.saturating_sub(self.first) < SHOWN_AT_LEAST {
            return None;
        }
        let mut tally: Vec<(String, u32, f32, Vec<Duration>)> = Vec::new();
        for (at, r) in &group {
            match tally.iter_mut().find(|(t, _, _, _)| *t == r.text) {
                Some(entry) => {
                    entry.1 += 1;
                    entry.2 = entry.2.max(r.confidence);
                    entry.3.push(*at);
                }
                None => tally.push((r.text.clone(), 1, r.confidence, vec![*at])),
            }
        }
        // Most votes, then the longest text (a frame caught mid-fade is
        // usually cut short), then the most confident.
        tally.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then(b.0.chars().count().cmp(&a.0.chars().count()))
                .then(b.2.total_cmp(&a.2))
        });
        let candidates: Vec<String> = tally.iter().map(|(t, _, _, _)| t.clone()).collect();
        let (text, votes, _, times) = tally.into_iter().next()?;
        let best_time = times[times.len() / 2];
        Some(Voted {
            text,
            votes,
            frames,
            time: self.first,
            best_time,
            last_time: self.last,
            candidates,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(text: &str) -> Reading {
        Reading {
            text: text.into(),
            confidence: 0.95,
        }
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn majority_wins_and_ends_when_the_message_goes() {
        let mut v = MessageVoter::new();
        assert_eq!(v.push(ms(0), Some(&r("みな sent out Tatsugiri!"))), None);
        assert_eq!(
            v.push(ms(125), Some(&r("みなと sent out Tatsugiri!"))),
            None
        );
        assert_eq!(
            v.push(ms(250), Some(&r("みなと sent out Tatsugiri!"))),
            None
        );
        assert_eq!(v.push(ms(375), None), None);
        let done = v.push(ms(900), None).unwrap();
        assert_eq!(done.text, "みなと sent out Tatsugiri!");
        assert_eq!((done.votes, done.frames, done.time), (2, 3, ms(0)));
    }

    #[test]
    fn fragments_join_their_message() {
        assert!(same_message(
            "Noel sent out Latios and Armarouge!",
            "tios and Armarouge!"
        ));
        assert!(!same_message(
            "Metagross fainted!",
            "The opposing Tatsugiri used Surf!"
        ));
    }

    #[test]
    fn a_different_message_closes_the_last_one() {
        let mut v = MessageVoter::new();
        v.push(ms(0), Some(&r("The opposing Tatsugiri used Surf!")));
        v.push(ms(250), Some(&r("The opposing Tatsugiri used Surf!")));
        let done = v.push(ms(375), Some(&r("Metagross fainted!"))).unwrap();
        assert_eq!(done.text, "The opposing Tatsugiri used Surf!");
        v.push(ms(625), Some(&r("Metagross fainted!")));
        assert_eq!(v.flush().unwrap().text, "Metagross fainted!");
        assert_eq!(v.flush(), None);
    }

    #[test]
    fn a_one_frame_flash_is_dropped() {
        let mut v = MessageVoter::new();
        v.push(ms(0), Some(&r("The Cpptmin negron user")));
        assert_eq!(v.push(ms(125), Some(&r("Calm Mind"))), None);
        assert_eq!(v.push(ms(900), None), None);
    }
}
