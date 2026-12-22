use jiff::{
    ToSpan, ZonedDateTime,
    civil::{Date, Weekday},
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeekStart {
    Sunday,
    Monday,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CalendarMonth {
    first: jiff::civil::Date,
    start_at: WeekStart,
}

pub struct CalendarCell {
    pub date: Date,
    pub in_month: bool,
}

impl CalendarCell {
    pub fn is_weekend(&self) -> bool {
        matches!(self.date.weekday(), Weekday::Saturday | Weekday::Sunday)
    }
}

impl CalendarMonth {
    pub fn with_week_start(start_at: WeekStart) -> Self {
        let d = ZonedDateTime::now();
        Self {
            first: d.date().first_of_month(),
            start_at,
        }
    }

    pub fn set_week_start(self, start_at: WeekStart) -> Self {
        Self {
            first: self.first,
            start_at,
        }
    }

    pub fn reset_to_today(&self) -> Self {
        Self::with_week_start(self.start_at)
    }

    pub fn is_same_month(&self, date: Date) -> bool {
        self.first == date.first_of_month()
    }

    pub fn with_date(&self, date: Date) -> Self {
        Self {
            first: date.first_of_month(),
            start_at: self.start_at,
        }
    }

    pub fn short_weekday_headers(&self) -> [&'static str; 7] {
        match self.start_at {
            WeekStart::Sunday => ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"],
            WeekStart::Monday => ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"],
        }
    }

    #[cfg(test)]
    pub fn title(&self) -> String {
        self.first.strftime("%B %Y").to_string()
    }

    pub fn short_title(&self) -> String {
        self.first.strftime("%b %Y").to_string()
    }

    pub fn prev(&self) -> Self {
        Self {
            first: self.first.yesterday().unwrap().first_of_month(),
            start_at: self.start_at,
        }
    }

    pub fn next(&self) -> Self {
        Self {
            first: self.first.last_of_month().tomorrow().unwrap(),
            start_at: self.start_at,
        }
    }

    fn leading_offset(&self) -> i8 {
        let day = self.first.weekday();
        match self.start_at {
            WeekStart::Sunday => day.to_sunday_zero_offset(),
            WeekStart::Monday => day.to_monday_zero_offset(),
        }
    }

    pub fn week_count(&self) -> usize {
        let total = self.leading_offset() as usize + self.first.days_in_month() as usize;
        total.div_ceil(7)
    }

    pub fn cells(&self) -> Vec<CalendarCell> {
        let offset = self.leading_offset();
        let count = self.week_count() * 7;
        let mut vec: Vec<CalendarCell> = Vec::with_capacity(count);
        let mut curr = self.first.checked_sub(offset.days()).unwrap();
        for _ in 0..count {
            vec.push(CalendarCell {
                date: curr,
                in_month: curr.month() == self.first.month(),
            });
            curr = curr.tomorrow().unwrap();
        }
        vec
    }

    #[cfg(test)]
    pub fn from_month(d: jiff::civil::Date) -> Self {
        Self {
            first: d.first_of_month(),
            start_at: WeekStart::Monday,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_titles() {
        let past = CalendarMonth::from_month(jiff::civil::date(2026, 10, 15));
        assert_eq!(past.title(), "October 2026");
        assert_eq!(past.prev().title(), "September 2026");
        assert_eq!(past.next().title(), "November 2026");
        assert_eq!(past.next().next().next().title(), "January 2027")
    }

    #[test]
    fn check_cells() {
        // October 1, 2026 is a Thursday (offset 3 with Monday start) -> 3 + 31 = 34 days -> 5 weeks (35 cells)
        let past = CalendarMonth::from_month(jiff::civil::date(2026, 10, 15));
        let cells = past.cells();

        assert_eq!(past.week_count(), 5);
        assert_eq!(cells.len(), 35);

        assert_eq!(cells[0].date, jiff::civil::date(2026, 9, 28));
        assert!(!cells[0].in_month);

        assert_eq!(cells[3].date, jiff::civil::date(2026, 10, 1));
        assert!(cells[3].in_month);

        assert_eq!(cells[33].date, jiff::civil::date(2026, 10, 31));
        assert!(cells[33].in_month);

        assert_eq!(cells[34].date, jiff::civil::date(2026, 11, 1));
        assert!(!cells[34].in_month);
    }

    #[test]
    fn check_six_week_month() {
        // August 1, 2026 is a Saturday (offset 5 with Monday start) -> 5 + 31 = 36 days -> 6 weeks (42 cells)
        let aug = CalendarMonth::from_month(jiff::civil::date(2026, 8, 10));
        let cells = aug.cells();

        assert_eq!(aug.week_count(), 6);
        assert_eq!(cells.len(), 42);
        assert_eq!(cells[0].date, jiff::civil::date(2026, 7, 27));
        assert_eq!(cells[5].date, jiff::civil::date(2026, 8, 1));
        assert_eq!(cells[35].date, jiff::civil::date(2026, 8, 31));
        assert_eq!(cells[41].date, jiff::civil::date(2026, 9, 6));
    }

    #[test]
    fn check_sunday_week_start_and_rollover() {
        let dec = CalendarMonth::from_month(jiff::civil::date(2026, 12, 31))
            .set_week_start(WeekStart::Sunday);
        assert_eq!(dec.short_weekday_headers()[0], "Su");
        assert!(dec.is_same_month(jiff::civil::date(2026, 12, 1)));
        assert!(!dec.is_same_month(jiff::civil::date(2027, 1, 1)));

        let jan = dec.with_date(jiff::civil::date(2027, 1, 1));
        assert!(jan.is_same_month(jiff::civil::date(2027, 1, 15)));
        assert_eq!(jan.short_weekday_headers()[0], "Su");
    }
}
