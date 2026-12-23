//! Game rules. No Windows code here, so it can be tested anywhere.

pub struct Kind {
    pub name: &'static str,
    pub base_cost: f64,
    /// Crumbs per second from one of these.
    pub rate: f64,
}

pub const BAKERS: [Kind; 5] = [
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
];

/// Past this level an upgrade is maxed out, which keeps the numbers finite.
const MAX_LEVEL: u32 = 30;

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Game {
    pub crumbs: f64,
    pub owned: [u32; 5],
    /// Each level doubles that baker's output.
    pub boost: [u32; 5],
    /// Each level doubles what a click is worth.
    pub finger: u32,
}

impl Game {
    pub fn per_click(&self) -> f64 {
        2f64.powi(self.finger as i32)
    }

    pub fn per_second(&self) -> f64 {
        (0..BAKERS.len())
            .map(|i| BAKERS[i].rate * f64::from(self.owned[i]) * 2f64.powi(self.boost[i] as i32))
            .sum()
    }

    pub fn click(&mut self) {
        self.crumbs += self.per_click();
    }

    pub fn tick(&mut self, seconds: f64) {
        self.crumbs += self.per_second() * seconds;
    }

    pub fn baker_cost(&self, i: usize) -> f64 {
        (BAKERS[i].base_cost * 1.15f64.powi(self.owned[i] as i32)).ceil()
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
        if self.pay(self.baker_cost(i)) {
            self.owned[i] = self.owned[i].saturating_add(1);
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

    pub fn save_text(&self) -> String {
        let list = |v: &[u32; 5]| v.map(|n| n.to_string()).join(",");
        format!(
            "crumbs={}\nowned={}\nboost={}\nfinger={}\n",
            self.crumbs,
            list(&self.owned),
            list(&self.boost),
            self.finger
        )
    }

    /// Returns `None` if the text is not a complete, sensible save.
    pub fn load_text(text: &str) -> Option<Game> {
        let field = |key: &str| {
            text.lines()
                .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
        };
        let list = |key: &str, max: u32| -> Option<[u32; 5]> {
            let values: Vec<u32> = field(key)?
                .split(',')
                .map(|n| n.parse().ok().filter(|n| *n <= max))
                .collect::<Option<_>>()?;
            values.try_into().ok()
        };
        let crumbs: f64 = field("crumbs")?.parse().ok()?;
        if !crumbs.is_finite() || crumbs < 0.0 {
            return None;
        }
        Some(Game {
            crumbs,
            owned: list("owned", 100_000)?,
            boost: list("boost", MAX_LEVEL)?,
            finger: field("finger")?.parse().ok().filter(|n| *n <= MAX_LEVEL)?,
        })
    }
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

    #[test]
    fn click_then_buy() {
        let mut g = Game::default();
        g.buy_baker(0);
        assert_eq!(g.owned[0], 0, "cannot buy with no crumbs");
        for _ in 0..15 {
            g.click();
        }
        g.buy_baker(0);
        assert_eq!((g.owned[0], g.crumbs), (1, 0.0));
        g.tick(10.0);
        assert!((g.crumbs - 2.0).abs() < 1e-9);
        assert!(g.baker_cost(0) > 15.0);
    }

    #[test]
    fn upgrades_double() {
        let mut g = Game {
            crumbs: 1e9,
            owned: [1, 0, 0, 0, 0],
            ..Game::default()
        };
        g.buy_finger();
        g.buy_boost(0);
        assert_eq!(g.per_click(), 2.0);
        assert!((g.per_second() - 0.4).abs() < 1e-9);
    }

    #[test]
    fn save_round_trip_and_bad_input() {
        let g = Game {
            crumbs: 1234.5,
            owned: [1, 2, 3, 4, 5],
            boost: [1, 0, 2, 0, 3],
            finger: 4,
        };
        assert_eq!(Game::load_text(&g.save_text()), Some(g));
        assert_eq!(Game::load_text(""), None);
        assert_eq!(
            Game::load_text("crumbs=NaN\nowned=0,0,0,0,0\nboost=0,0,0,0,0\nfinger=0"),
            None
        );
        assert_eq!(
            Game::load_text("crumbs=1\nowned=0,0\nboost=0,0,0,0,0\nfinger=0"),
            None
        );
    }

    #[test]
    fn numbers_read_well() {
        assert_eq!(pretty(950.9), "950");
        assert_eq!(pretty(12_400.0), "12,400");
        assert_eq!(pretty(3_250_000.0), "3.25 million");
    }
}
