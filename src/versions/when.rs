//! When a version was saved, in the writer's language and the computer's time
//! zone.

use crate::i18n::text_in;

const SHORT_MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// A day in the computer's time zone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Day {
    pub year: i32,
    /// From 1 to 12.
    pub month: u32,
    pub day: u32,
}

/// A time on this computer's clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Moment {
    pub day: Day,
    pub hour: u32,
    pub minute: u32,
}

impl Moment {
    pub fn now() -> Self {
        Self::of(&js_sys::Date::new_0())
    }

    /// `None` for a version whose time is damaged.
    pub fn read(time: &str) -> Option<Self> {
        let date = js_sys::Date::new(&time.into());
        (!time.is_empty() && !date.get_time().is_nan()).then(|| Self::of(&date))
    }

    fn of(date: &js_sys::Date) -> Self {
        Self {
            day: Day {
                year: date.get_full_year() as i32,
                month: date.get_month() + 1,
                day: date.get_date(),
            },
            hour: date.get_hours(),
            minute: date.get_minutes(),
        }
    }

    fn clock(self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }
}

impl Day {
    fn before(self) -> Self {
        let Self { year, month, day } = self;
        if day > 1 {
            return Self {
                day: day - 1,
                ..self
            };
        }
        let (year, month) = if month == 1 {
            (year - 1, 12)
        } else {
            (year, month - 1)
        };
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let day = match month {
            2 if leap => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        };
        Self { year, month, day }
    }

    fn named(self, months: &[&str; 12], swedish: bool) -> String {
        let month = months[(self.month as usize - 1) % 12];
        format!("{} {}", self.day, text_in(month, swedish))
    }
}

/// As the timeline shows it: the time for today and yesterday, or else the day.
pub(crate) fn short(then: Moment, today: Day, swedish: bool) -> String {
    let day = then.day;
    if day == today {
        text_in(&format!("Today {}", then.clock()), swedish)
    } else if day == today.before() {
        text_in(&format!("Yesterday {}", then.clock()), swedish)
    } else if day.year == today.year {
        day.named(&SHORT_MONTHS, swedish)
    } else {
        format!("{} {}", day.named(&SHORT_MONTHS, swedish), day.year)
    }
}

pub(crate) fn full(then: Moment, swedish: bool) -> String {
    let day = then.day.named(&MONTHS, swedish);
    format!("{day} {}, {}", then.day.year, then.clock())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> Moment {
        Moment {
            day: Day { year, month, day },
            hour,
            minute,
        }
    }

    #[test]
    fn when_is_short_and_translated() {
        let today = at(2026, 12, 14, 0, 0).day;
        for (then, english, swedish) in [
            (at(2026, 12, 14, 14, 10), "Today 14:10", "Idag 14:10"),
            (at(2026, 12, 13, 9, 5), "Yesterday 09:05", "Igår 09:05"),
            (at(2026, 12, 12, 23, 59), "12 Dec", "12 dec."),
            (at(2026, 5, 3, 8, 0), "3 May", "3 maj"),
            (at(2025, 12, 12, 8, 0), "12 Dec 2025", "12 dec. 2025"),
            // The clock of another computer can be ahead.
            (at(2026, 12, 15, 8, 0), "15 Dec", "15 dec."),
        ] {
            assert_eq!(short(then, today, false), english);
            assert_eq!(short(then, today, true), swedish);
        }
        let then = at(2025, 3, 9, 7, 4);
        assert_eq!(full(then, false), "9 March 2025, 07:04");
        assert_eq!(full(then, true), "9 mars 2025, 07:04");
    }

    #[test]
    fn yesterday_can_be_in_another_month_or_year() {
        for (today, yesterday) in [
            ((2026, 1, 1), (2025, 12, 31)),
            ((2026, 3, 1), (2026, 2, 28)),
            ((2028, 3, 1), (2028, 2, 29)),
            ((2100, 3, 1), (2100, 2, 28)),
            ((2026, 5, 1), (2026, 4, 30)),
        ] {
            let day = |(year, month, day)| Day { year, month, day };
            assert_eq!(day(today).before(), day(yesterday));
        }
    }

    #[test]
    fn every_month_has_a_swedish_name() {
        // "April", "September" and "November" differ only in the first letter.
        for month in SHORT_MONTHS.iter().chain(&MONTHS) {
            assert_ne!(text_in(month, true), *month);
        }
    }
}
