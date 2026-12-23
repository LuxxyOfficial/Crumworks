//! Game rules. No Windows code here, so it can be tested anywhere.

pub struct Kind {
    pub name: &'static str,
    pub base_cost: f64,
    /// Crumbs per second from one of these.
    pub rate: f64,
}

pub const BAKERS: [Kind; 8] = [
    Kind {
        name: "Rolling Pin",
        base_cost: 15.0,
        rate: 0.2,
    },
    Kind {
        name: "Night Baker",
        base_cost: 100.0,
        rate: 1.0,
    },
    Kind {
        name: "Brick Oven",
        base_cost: 1_100.0,
        rate: 8.0,
    },
    Kind {
        name: "Dough Mill",
        base_cost: 12_000.0,
        rate: 47.0,
    },
    Kind {
        name: "Crumb Reactor",
        base_cost: 130_000.0,
        rate: 260.0,
    },
    Kind {
        name: "Sugar Refinery",
        base_cost: 1_400_000.0,
        rate: 1_400.0,
    },
    Kind {
        name: "Clockwork Village",
        base_cost: 20_000_000.0,
        rate: 7_800.0,
    },
    Kind {
        name: "Moon Bakery",
        base_cost: 330_000_000.0,
        rate: 44_000.0,
    },
];
const N: usize = BAKERS.len();

pub struct Perk {
    pub name: &'static str,
    pub about: &'static str,
    /// Price in starter.
    pub cost: u64,
}

pub const PERKS: [Perk; 4] = [
    Perk {
        name: "Head Start",
        about: "Begin each bake with 10 pins",
        cost: 1,
    },
    Perk {
        name: "Night Shift",
        about: "Away baking: 75%, not 50%",
        cost: 3,
    },
    Perk {
        name: "Warm Hands",
        about: "Clicks add 1% of your rate",
        cost: 5,
    },
    Perk {
        name: "Bulk Flour",
        about: "Bakers cost 10% less",
        cost: 10,
    },
];
const HEAD_START: usize = 0;
const NIGHT_SHIFT: usize = 1;
const WARM_HANDS: usize = 2;
const BULK_FLOUR: usize = 3;

/// Past this level an upgrade is maxed out, which keeps the numbers finite.
const MAX_LEVEL: u32 = 30;
const MAX_OWNED: u32 = 4_000;
/// Time away counts for at most this long.
pub const MAX_AWAY: u64 = 30 * 24 * 60 * 60;
/// Lifetime crumbs needed for the first starter.
const FIRST_STARTER: f64 = 10_000_000.0;

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Game {
    pub crumbs: f64,
    /// Everything ever baked, across all bakes. Decides how much starter you get.
    pub lifetime: f64,
    pub owned: [u32; N],
    /// Each level doubles that baker's output.
    pub boost: [u32; N],
    /// Each level doubles what a click is worth.
    pub finger: u32,
    /// All starter ever earned. Each one is +10% to everything, spent or not.
    pub starter: u64,
    pub perks: [bool; PERKS.len()],
}

impl Game {
    pub fn bonus(&self) -> f64 {
        1.0 + 0.1 * self.starter as f64
    }

    pub fn per_click(&self) -> f64 {
        let warm = if self.perks[WARM_HANDS] {
            0.01 * self.per_second()
        } else {
            0.0
        };
        2f64.powi(self.finger as i32) * self.bonus() + warm
    }

    pub fn per_second(&self) -> f64 {
        let base: f64 = (0..N)
            .map(|i| BAKERS[i].rate * f64::from(self.owned[i]) * 2f64.powi(self.boost[i] as i32))
            .sum();
        base * self.bonus()
    }

    fn earn(&mut self, amount: f64) {
        self.crumbs = (self.crumbs + amount).min(f64::MAX);
        self.lifetime = (self.lifetime + amount).min(f64::MAX);
    }

    pub fn click(&mut self) {
        self.earn(self.per_click());
    }

    pub fn tick(&mut self, seconds: f64) {
        self.earn(self.per_second() * seconds);
    }

    pub fn away_share(&self) -> f64 {
        if self.perks[NIGHT_SHIFT] {
            0.75
        } else {
            0.5
        }
    }

    /// Credit time spent away and return what was baked.
    pub fn away(&mut self, seconds: u64) -> f64 {
        let made = self.per_second() * seconds.min(MAX_AWAY) as f64 * self.away_share();
        self.earn(made);
        made
    }

    pub fn baker_cost(&self, i: usize) -> f64 {
        let discount = if self.perks[BULK_FLOUR] { 0.9 } else { 1.0 };
        (BAKERS[i].base_cost * 1.15f64.powi(self.owned[i] as i32) * discount).ceil()
    }

    pub fn boost_cost(&self, i: usize) -> Option<f64> {
        (self.boost[i] < MAX_LEVEL)
            .then(|| BAKERS[i].base_cost * 10.0 * 8f64.powi(self.boost[i] as i32))
    }

    pub fn finger_cost(&self) -> Option<f64> {
        (self.finger < MAX_LEVEL).then(|| 50.0 * 8f64.powi(self.finger as i32))
    }

    fn pay(&mut self, cost: f64) -> bool {
        let ok = self.crumbs >= cost;
        if ok {
            self.crumbs -= cost;
        }
        ok
    }

    pub fn buy_baker(&mut self, i: usize) {
        if self.owned[i] < MAX_OWNED && self.pay(self.baker_cost(i)) {
            self.owned[i] += 1;
        }
    }

    pub fn buy_boost(&mut self, i: usize) {
        if let Some(cost) = self.boost_cost(i) {
            if self.pay(cost) {
                self.boost[i] += 1;
            }
        }
    }

    pub fn buy_finger(&mut self) {
        if let Some(cost) = self.finger_cost() {
            if self.pay(cost) {
                self.finger += 1;
            }
        }
    }

    /// Starter a second bake would add right now.
    pub fn starter_waiting(&self) -> u64 {
        let total = (self.lifetime / FIRST_STARTER).sqrt() as u64;
        total.saturating_sub(self.starter)
    }

    /// Lifetime crumbs at which one more starter appears.
    pub fn next_starter_at(&self) -> f64 {
        let next = (self.starter + self.starter_waiting()) as f64 + 1.0;
        next * next * FIRST_STARTER
    }

    pub fn starter_free(&self) -> u64 {
        let spent: u64 = (0..PERKS.len())
            .filter(|&i| self.perks[i])
            .map(|i| PERKS[i].cost)
            .sum();
        self.starter.saturating_sub(spent)
    }

    pub fn buy_perk(&mut self, i: usize) {
        if !self.perks[i] && self.starter_free() >= PERKS[i].cost {
            self.perks[i] = true;
        }
    }

    /// Start over, keeping lifetime total, starter and perks.
    pub fn second_bake(&mut self) {
        let gain = self.starter_waiting();
        if gain == 0 {
            return;
        }
        *self = Game {
            lifetime: self.lifetime,
            starter: self.starter + gain,
            perks: self.perks,
            ..Game::default()
        };
        if self.perks[HEAD_START] {
            self.owned[0] = 10;
        }
    }

    /// The save file: readable text, stamped with when it was written and
    /// ending in a checksum that catches damaged files.
    pub fn save_text(&self, now: u64) -> String {
        let list = |v: &[u32]| v.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
        let body = format!(
            "{HEADER}\nsaved={now}\ncrumbs={}\nlifetime={}\nowned={}\nboost={}\nfinger={}\nstarter={}\nperks={}\n",
            self.crumbs,
            self.lifetime,
            list(&self.owned),
            list(&self.boost),
            self.finger,
            self.starter,
            list(&self.perks.map(u32::from)),
        );
        format!("{body}check={:016x}\n", checksum(&body))
    }

    /// Returns the game and when it was saved (unknown for version 0.1 saves),
    /// or `None` if the text is not a complete, sensible save.
    pub fn load_text(text: &str) -> Option<(Game, Option<u64>)> {
        // Editors like to add byte order marks and Windows line endings.
        let text = text.trim_start_matches('\u{feff}').replace('\r', "");
        let current = text.starts_with(HEADER);
        if current {
            let at = text.rfind("check=")?;
            let stated = u64::from_str_radix(text[at + 6..].trim(), 16).ok()?;
            if stated != checksum(&text[..at]) {
                return None;
            }
        } else if !text.starts_with("crumbs=") {
            return None;
        }
        let field = |key: &str| {
            text.lines()
                .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
        };
        let number = |key: &str| {
            field(key)?
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite() && *n >= 0.0)
        };
        // Shorter lists are padded, so saves survive new bakers being added.
        let list = |key: &str, max: u32| -> Option<[u32; N]> {
            let mut out = [0; N];
            for (i, n) in field(key)?.split(',').enumerate() {
                *out.get_mut(i)? = n.parse().ok().filter(|n| *n <= max)?;
            }
            Some(out)
        };
        let mut game = Game {
            crumbs: number("crumbs")?,
            owned: list("owned", MAX_OWNED)?,
            boost: list("boost", MAX_LEVEL)?,
            finger: field("finger")?.parse().ok().filter(|n| *n <= MAX_LEVEL)?,
            ..Game::default()
        };
        if !current {
            game.lifetime = game.crumbs;
            return Some((game, None));
        }
        game.lifetime = number("lifetime")?;
        game.starter = field("starter")?.parse().ok()?;
        let perks = list("perks", 1)?;
        game.perks = std::array::from_fn(|i| perks[i] == 1);
        Some((game, Some(field("saved")?.parse().ok()?)))
    }
}

const HEADER: &str = "CRUMWORKS 2";

/// FNV-1a. Spots accidents, not cheating.
fn checksum(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    })
}

/// "14 days", "3 hours", "5 minutes".
pub fn duration(seconds: u64) -> String {
    let (n, unit) = match seconds {
        86_400.. => (seconds / 86_400, "day"),
        3_600.. => (seconds / 3_600, "hour"),
        60.. => (seconds / 60, "minute"),
        _ => (seconds, "second"),
    };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

/// Short, readable numbers: 950, 12,400, 3.25 million.
pub fn pretty(n: f64) -> String {
    const UNITS: [&str; 6] = [
        "million",
        "billion",
        "trillion",
        "quadrillion",
        "quintillion",
        "sextillion",
    ];
    if n >= 1e24 {
        return format!("{n:.2e}");
    }
    if n >= 1e6 {
        let mut value = n / 1e6;
        let mut unit = 0;
        while value >= 1000.0 && unit + 1 < UNITS.len() {
            value /= 1000.0;
            unit += 1;
        }
        return format!("{value:.2} {}", UNITS[unit]);
    }
    let whole = n.floor() as u64;
    if whole >= 1000 {
        format!("{},{:03}", whole / 1000, whole % 1000)
    } else {
        whole.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rich() -> Game {
        Game {
            crumbs: 1e12,
            lifetime: 1e12,
            ..Game::default()
        }
    }

    #[test]
    fn click_then_buy() {
        let mut g = Game::default();
        g.buy_baker(0);
        assert_eq!(g.owned[0], 0, "cannot buy with no crumbs");
        for _ in 0..15 {
            g.click();
        }
        g.buy_baker(0);
        assert_eq!((g.owned[0], g.crumbs, g.lifetime), (1, 0.0, 15.0));
        g.tick(10.0);
        assert!((g.crumbs - 2.0).abs() < 1e-9);
    }

    #[test]
    fn away_time_is_shared_and_capped() {
        let mut g = Game {
            owned: [0, 1, 0, 0, 0, 0, 0, 0],
            ..Game::default()
        };
        assert_eq!(g.away(100), 50.0);
        assert_eq!(g.away(MAX_AWAY * 10), MAX_AWAY as f64 * 0.5);
        g.perks[NIGHT_SHIFT] = true;
        assert_eq!(g.away(100), 75.0);
    }

    #[test]
    fn second_bake_keeps_the_right_things() {
        let mut g = rich();
        g.owned[3] = 5;
        assert_eq!(g.starter_waiting(), 316);
        g.second_bake();
        assert_eq!(
            (g.starter, g.crumbs, g.owned[3], g.lifetime),
            (316, 0.0, 0, 1e12)
        );
        assert_eq!(g.starter_waiting(), 0);
        g.buy_perk(HEAD_START);
        g.buy_perk(HEAD_START);
        assert_eq!(g.starter_free(), 315);
        assert!((g.bonus() - 32.6).abs() < 1e-9, "spending keeps the bonus");
        g.lifetime = g.next_starter_at();
        g.second_bake();
        assert_eq!((g.starter, g.owned[0]), (317, 10));
    }

    #[test]
    fn nothing_to_gain_means_no_reset() {
        let mut g = Game {
            crumbs: 5.0,
            lifetime: 5.0,
            ..Game::default()
        };
        g.second_bake();
        assert_eq!(g.crumbs, 5.0);
    }

    #[test]
    fn save_round_trip_and_damage() {
        let mut g = rich();
        g.owned = [1, 2, 3, 4, 5, 6, 7, 8];
        g.boost[7] = 3;
        g.starter = 9;
        g.perks = [true, false, true, false];
        let text = g.save_text(1_000);
        assert_eq!(Game::load_text(&text), Some((g.clone(), Some(1_000))));
        let windows = format!("\u{feff}{}", text.replace('\n', "\r\n"));
        assert_eq!(Game::load_text(&windows), Some((g, Some(1_000))));
        assert_eq!(
            Game::load_text(&text.replace("starter=9", "starter=99")),
            None
        );
        assert_eq!(Game::load_text(""), None);
        assert_eq!(Game::load_text("hello"), None);
    }

    #[test]
    fn old_saves_still_load() {
        let (g, saved) =
            Game::load_text("crumbs=40\nowned=3,0,0,0,0\nboost=0,0,0,0,0\nfinger=1\n").unwrap();
        assert_eq!(
            (g.crumbs, g.lifetime, g.owned[0], g.finger, saved),
            (40.0, 40.0, 3, 1, None)
        );
    }

    #[test]
    fn numbers_and_times_read_well() {
        assert_eq!(pretty(950.9), "950");
        assert_eq!(pretty(12_400.0), "12,400");
        assert_eq!(pretty(3_250_000.0), "3.25 million");
        assert_eq!(duration(14 * 86_400 + 5), "14 days");
        assert_eq!(duration(3_600), "1 hour");
    }
}
