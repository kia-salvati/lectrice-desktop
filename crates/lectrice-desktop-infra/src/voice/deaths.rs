use std::time::{Duration, Instant};

/// How often the program may break before the voice counts as lost.
const TOO_MANY: usize = 3;

struct Death {
    at: Instant,
    /// The sentence it was speaking.
    sentence: Option<u32>,
}

/// When the program broke lately. A sentence that breaks it every time says nothing against the program once another one works.
pub struct Deaths {
    within: Duration,
    recent: Vec<Death>,
    left_out: Option<u32>,
}

impl Deaths {
    pub fn new(within: Duration) -> Self {
        Self { within, recent: Vec::new(), left_out: None }
    }

    /// Whether this was one too many.
    pub fn count(&mut self, now: Instant, sentence: Option<u32>) -> bool {
        self.recent.retain(|death| now.duration_since(death.at) < self.within);
        self.recent.push(Death { at: now, sentence });
        self.recent.len() >= TOO_MANY
    }

    /// This sentence isn't tried again.
    pub fn leave_out(&mut self, sentence: u32) {
        self.left_out = Some(sentence);
    }

    /// A sentence was spoken.
    pub fn worked(&mut self) {
        if let Some(culprit) = self.left_out.take() {
            self.recent.retain(|death| death.sentence != Some(culprit));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WITHIN: Duration = Duration::from_secs(600);

    fn after(start: Instant, seconds: u64) -> Instant {
        start + Duration::from_secs(seconds)
    }

    #[test]
    fn three_in_ten_minutes_are_too_many_and_older_ones_are_forgotten() {
        let start = Instant::now();
        let mut deaths = Deaths::new(WITHIN);
        assert!(!deaths.count(start, Some(1)));
        assert!(!deaths.count(after(start, 300), None));
        assert!(!deaths.count(after(start, 600), Some(2)), "the first is ten minutes ago");
        assert!(deaths.count(after(start, 601), Some(3)));
    }

    #[test]
    fn a_sentence_that_breaks_it_counts_no_more_once_another_one_works() {
        let start = Instant::now();
        let mut deaths = Deaths::new(WITHIN);
        for sentence in 0..10 {
            assert!(!deaths.count(start, Some(sentence)));
            assert!(!deaths.count(start, Some(sentence)));
            deaths.leave_out(sentence);
            deaths.worked();
        }
        assert!(!deaths.count(start, None));
        deaths.worked();
        assert!(!deaths.count(start, None), "only the sentence that was left out is forgiven");
        assert!(deaths.count(start, None));
    }

    #[test]
    fn two_sentences_in_a_row_that_break_it_are_too_many() {
        let start = Instant::now();
        let mut deaths = Deaths::new(WITHIN);
        assert!(!deaths.count(start, Some(1)));
        assert!(!deaths.count(start, Some(1)));
        deaths.leave_out(1);
        assert!(deaths.count(start, Some(2)), "nothing has worked since");
    }
}
