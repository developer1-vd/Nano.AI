//! Bolt, the little servo-bot that cheers you up. (Same Bolt as in Servo.)
//! Pure logic (no drawing) so the behaviour is testable.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    Idle,
    Working,
    Done,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mood {
    Content,
    Busy,
    Happy,
    Sad,
    Sleepy,
}

const POKES: [&str; 8] = [
    "Hehe, that tickles!",
    "You're doing great today.",
    "Small steps add up.",
    "Water break? I'll keep watch.",
    "Have I mentioned you're awesome?",
    "Beep boop. Proud of you.",
    "Stretch those shoulders!",
    "Take a deep breath. You've got this.",
];
const WORKING: [&str; 6] = [
    "Thinking hard on your behalf…",
    "One moment, working on it!",
    "Servos engaged. Hang tight!",
    "Good question. Good vibes.",
    "Almost there, probably.",
    "I believe in this answer.",
];
const DONE: [&str; 5] = [
    "There you go!",
    "Done! That went smoothly.",
    "Ta-da!",
    "Look at you, asking great questions!",
    "Nailed it!",
];
const ERROR: [&str; 5] = [
    "It happens to everyone. Let's try again.",
    "Not your fault. Check the message and retry.",
    "Tiny hiccup. You're still doing great.",
    "Errors are just hints in disguise.",
    "Deep breath. We've got this.",
];
const SLEEPY: &str = "zzz… wake me when you need me.";

pub struct Pet {
    mood: Mood,
    until: f64,
    message: String,
    bubble_until: f64,
    last_activity: Activity,
    last_event: f64,
    last_cheer: f64,
    counter: usize,
}

impl Pet {
    pub fn new(now: f64) -> Self {
        Self {
            mood: Mood::Content,
            until: 0.0,
            message: "Hi! I'm Bolt. Poke me if you need a smile.".into(),
            bubble_until: now + 6.0,
            last_activity: Activity::Idle,
            last_event: now,
            last_cheer: now,
            counter: 0,
        }
    }

    pub fn mood(&self) -> Mood {
        self.mood
    }
    pub fn message(&self) -> &str {
        &self.message
    }
    /// Whether the speech bubble should currently be shown.
    pub fn speaking(&self, now: f64) -> bool {
        now < self.bubble_until
    }

    fn pick(&mut self, list: &[&str]) -> String {
        self.counter += 1;
        list[self.counter % list.len()].to_string()
    }

    fn set(&mut self, now: f64, mood: Mood, secs: f64, msg: String) {
        self.mood = mood;
        self.until = now + secs;
        self.message = msg;
        self.bubble_until = if secs.is_finite() {
            now + secs + 1.0
        } else {
            f64::INFINITY
        };
        self.last_event = now;
        self.last_cheer = now;
    }

    pub fn poke(&mut self, now: f64) {
        let m = self.pick(&POKES);
        self.set(now, Mood::Happy, 3.0, m);
    }

    /// Advance the pet; call every frame with the current time and what Servo is doing.
    pub fn update(&mut self, now: f64, activity: Activity) {
        if activity != self.last_activity {
            match activity {
                Activity::Working => {
                    let m = self.pick(&WORKING);
                    self.set(now, Mood::Busy, f64::INFINITY, m);
                }
                Activity::Done => {
                    let m = self.pick(&DONE);
                    self.set(now, Mood::Happy, 5.0, m);
                }
                Activity::Error => {
                    let m = self.pick(&ERROR);
                    self.set(now, Mood::Sad, 6.0, m);
                }
                Activity::Idle => self.last_event = now,
            }
            self.last_activity = activity;
        }
        match activity {
            // keep cheering gently on long jobs
            Activity::Working if now - self.last_cheer > 14.0 => {
                let m = self.pick(&WORKING);
                self.set(now, Mood::Busy, f64::INFINITY, m);
            }
            Activity::Working => {}
            _ => {
                if now >= self.until && self.mood != Mood::Content && self.mood != Mood::Sleepy {
                    self.mood = Mood::Content;
                }
                if self.mood == Mood::Content && now - self.last_event > 90.0 {
                    self.mood = Mood::Sleepy;
                    self.message = SLEEPY.into();
                    self.bubble_until = f64::INFINITY;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_content_and_greets() {
        let p = Pet::new(0.0);
        assert_eq!(p.mood(), Mood::Content);
        assert!(p.message().contains("Bolt"));
    }

    #[test]
    fn cheers_for_work_success_and_failure() {
        let mut p = Pet::new(0.0);
        p.update(1.0, Activity::Working);
        assert_eq!(p.mood(), Mood::Busy);
        p.update(5.0, Activity::Done);
        assert_eq!(p.mood(), Mood::Happy);
        assert!(DONE.contains(&p.message()));
        p.update(11.0, Activity::Done); // celebration over
        assert_eq!(p.mood(), Mood::Content);

        p.update(12.0, Activity::Working);
        p.update(13.0, Activity::Error);
        assert_eq!(p.mood(), Mood::Sad);
        assert!(ERROR.contains(&p.message())); // comforting, never blaming
        p.update(20.0, Activity::Error);
        assert_eq!(p.mood(), Mood::Content);
    }

    #[test]
    fn poke_makes_it_happy_for_a_moment() {
        let mut p = Pet::new(0.0);
        p.poke(10.0);
        assert_eq!(p.mood(), Mood::Happy);
        assert!(POKES.contains(&p.message()));
        p.update(12.0, Activity::Idle);
        assert_eq!(p.mood(), Mood::Happy);
        p.update(14.0, Activity::Idle);
        assert_eq!(p.mood(), Mood::Content);
    }

    #[test]
    fn bubble_shows_then_hides() {
        let mut p = Pet::new(0.0);
        assert!(p.speaking(1.0)); // greeting
        assert!(!p.speaking(7.0));
        p.poke(10.0);
        assert!(p.speaking(11.0));
        assert!(!p.speaking(20.0));
        p.update(21.0, Activity::Working);
        assert!(p.speaking(500.0)); // stays while working
        p.update(501.0, Activity::Idle);
        p.update(700.0, Activity::Idle); // dozes off, bubble stays
        assert!(p.speaking(701.0));
    }

    #[test]
    fn pokes_vary() {
        let mut p = Pet::new(0.0);
        p.poke(1.0);
        let a = p.message().to_string();
        p.poke(2.0);
        assert_ne!(a, p.message());
    }

    #[test]
    fn falls_asleep_when_idle_and_wakes_on_activity() {
        let mut p = Pet::new(0.0);
        p.update(30.0, Activity::Idle);
        assert_eq!(p.mood(), Mood::Content);
        p.update(100.0, Activity::Idle);
        assert_eq!(p.mood(), Mood::Sleepy);
        p.update(101.0, Activity::Working);
        assert_eq!(p.mood(), Mood::Busy);
        p.poke(110.0);
        assert_eq!(p.mood(), Mood::Happy);
    }

    #[test]
    fn encourages_again_on_long_jobs() {
        let mut p = Pet::new(0.0);
        p.update(1.0, Activity::Working);
        let first = p.message().to_string();
        p.update(10.0, Activity::Working);
        assert_eq!(p.message(), first);
        p.update(16.0, Activity::Working);
        assert_ne!(p.message(), first);
        assert_eq!(p.mood(), Mood::Busy);
    }
}
