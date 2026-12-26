//! What cloud models cost, month by month and meeting by meeting. It is
//! worked out from the price list and the sound that was sent. The
//! provider's bill is what counts.

use jiff::{Timestamp, Zoned, tz::TimeZone};

use crate::store::{Recording, Spent};

/// What one meeting cost with one model, in one month.
#[derive(Debug, Clone, PartialEq)]
pub struct Cost {
    /// The recording's ID. Empty where that wasn't written down.
    pub id: String,
    /// None: the recording was deleted.
    pub title: Option<String>,
    /// When the meeting was, or when it was paid for if the meeting is
    /// gone. In seconds since 1970.
    pub at: i64,
    /// The model's ID.
    pub model: String,
    /// The sound that was sent: both sides of a call, without the silence.
    pub ms: i64,
    pub dollars: f64,
}

/// A month in which something was paid.
#[derive(Debug, Clone, PartialEq)]
pub struct Month {
    pub year: i16,
    /// 1 to 12.
    pub month: i8,
    /// The newest first.
    pub costs: Vec<Cost>,
}

impl Month {
    pub fn dollars(&self) -> f64 {
        self.costs.iter().map(|c| c.dollars).sum()
    }

    pub fn ms(&self) -> i64 {
        self.costs.iter().map(|c| c.ms).sum()
    }

    /// How many recordings these are. (One of them can have two costs, of
    /// two models.)
    pub fn meetings(&self) -> usize {
        let mut ids: Vec<&str> = self.costs.iter().map(|c| c.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        ids.len()
    }
}

/// The month so many before the one of `now`.
pub fn before(now: &Zoned, months: i32) -> (i16, i8) {
    let n = i32::from(now.year()) * 12 + i32::from(now.month()) - 1 - months;
    (n.div_euclid(12) as i16, (n.rem_euclid(12) + 1) as i8)
}

/// Every month with costs, and this one. The newest first. What was paid
/// belongs to the month in which it was paid.
pub fn months(spent: &[Spent], recordings: &[Recording], now: &Zoned) -> Vec<Month> {
    let this = before(now, 0);
    let mut out = vec![Month { year: this.0, month: this.1, costs: Vec::new() }];
    for s in spent {
        let when = Timestamp::from_second(s.at).unwrap_or_default().to_zoned(now.time_zone().clone());
        let (year, month) = before(&when, 0);
        let at = out.iter().position(|m| (m.year, m.month) == (year, month)).unwrap_or_else(|| {
            out.push(Month { year, month, costs: Vec::new() });
            out.len() - 1
        });
        let costs = &mut out[at].costs;
        // (A meeting is sent in parts, and each is paid for.)
        if let Some(c) = costs.iter_mut().find(|c| c.id == s.id && c.model == s.model) {
            c.ms += s.ms;
            c.dollars += s.dollars;
            continue;
        }
        let r = recordings.iter().find(|r| r.id == s.id);
        let began = r.and_then(|r| r.started.parse::<Timestamp>().ok()).map(|t| t.as_second());
        costs.push(Cost { id: s.id.clone(), title: r.map(|r| r.title.clone()), at: began.unwrap_or(s.at), model: s.model.clone(), ms: s.ms, dollars: s.dollars });
    }
    out.sort_by_key(|m| std::cmp::Reverse((m.year, m.month)));
    for m in &mut out {
        m.costs.sort_by_key(|c| std::cmp::Reverse(c.at));
    }
    out
}

/// One field of a CSV file. A title comes from whoever made the meeting,
/// so one that a spreadsheet would take for a formula is made plain text.
fn field(text: &str) -> String {
    let text = if text.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{text}") } else { text.to_owned() };
    if text.contains([',', '"', '\n', '\r']) { format!("\"{}\"", text.replace('"', "\"\"")) } else { text }
}

/// These costs as a table for a spreadsheet.
pub fn csv<'a>(costs: impl IntoIterator<Item = &'a Cost>, model: impl Fn(&str) -> String, zone: &TimeZone) -> String {
    let mut out = String::from("Date,Meeting,Model,Minutes sent,US dollars\r\n");
    for c in costs {
        let at = Timestamp::from_second(c.at).unwrap_or_default().to_zoned(zone.clone());
        let title = c.title.as_deref().unwrap_or("(deleted)");
        out += &format!("{},{},{},{:.1},{:.4}\r\n", at.strftime("%Y-%m-%d %H:%M"), field(title), field(&model(&c.model)), c.ms as f64 / 60_000.0, c.dollars);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> Zoned {
        format!("{s}[Europe/Amsterdam]").parse().unwrap()
    }

    fn paid(when: &str, id: &str, model: &str, dollars: f64) -> Spent {
        Spent { at: at(when).timestamp().as_second(), id: id.into(), model: model.into(), ms: 60_000, dollars }
    }

    #[test]
    fn a_meeting_is_one_line_in_the_month_it_was_paid() {
        let r = Recording { id: "a".into(), title: "Standup".into(), started: at("2026-11-30T23:00:00").timestamp().to_string(), ..Recording::default() };
        let spent = [
            paid("2026-12-01T00:10:00", "a", "g", 0.1),
            paid("2026-12-01T00:11:00", "a", "g", 0.2),
            paid("2026-12-05T10:00:00", "a", "h", 0.5),
            paid("2026-12-06T10:00:00", "gone", "g", 1.0),
            paid("2026-09-30T23:59:00", "gone", "g", 2.0),
        ];
        let all = months(&spent, &[r], &at("2027-01-02T10:00:00"));
        assert_eq!(all.iter().map(|m| (m.year, m.month)).collect::<Vec<_>>(), [(2027, 1), (2026, 12), (2026, 9)]);
        assert_eq!((all[0].costs.len(), all[0].dollars()), (0, 0.0));
        let dec = &all[1];
        assert_eq!((dec.costs.len(), dec.meetings(), dec.ms()), (3, 2, 240_000));
        assert!((dec.dollars() - 1.8).abs() < 1e-9);
        assert_eq!((dec.costs[0].title.clone(), dec.costs[1].title.clone()), (None, Some("Standup".into())));
        // (The meeting's own day, not the day of the payment.)
        assert_eq!(dec.costs[1].at, at("2026-11-30T23:00:00").timestamp().as_second());
    }

    #[test]
    fn months_go_back_over_a_new_year() {
        assert_eq!([0, 1, 2, 14].map(|n| before(&at("2026-02-28T10:00:00"), n)), [(2026, 2), (2026, 1), (2025, 12), (2024, 12)]);
    }

    #[test]
    fn a_title_can_break_neither_the_table_nor_the_spreadsheet() {
        let cost = |title: &str| Cost { id: "a".into(), title: Some(title.into()), at: at("2026-12-26T10:00:00").timestamp().as_second(), model: "g".into(), ms: 90_000, dollars: 0.28542 };
        let zone = TimeZone::get("Europe/Amsterdam").unwrap();
        let out = csv(&[cost("Q1, \"plan\""), cost("=HYPERLINK(1)")], |_| "Google".into(), &zone);
        assert_eq!(out, "Date,Meeting,Model,Minutes sent,US dollars\r\n2026-12-26 10:00,\"Q1, \"\"plan\"\"\",Google,1.5,0.2854\r\n2026-12-26 10:00,'=HYPERLINK(1),Google,1.5,0.2854\r\n");
    }
}
