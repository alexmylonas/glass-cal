use jiff::{ToSpan, ZonedDateTime, civil::Date};

pub enum WeekStart {
    Sunday,
    Monday,
}

pub struct CalendarMonth {
    first: jiff::civil::Date,
    start_at: WeekStart,
}

pub struct CalendarCell {
    pub date: Date,
    pub in_month: bool,
}
const DIPLAYED_DATES: i8 = 7 * 6;

impl CalendarMonth {
    pub fn new() -> Self {
        let d = ZonedDateTime::now();
        Self {
            first: d.date().first_of_month(),
            start_at: WeekStart::Monday,
        }
    }
    pub fn weekday_headers(&self) -> [&'static str; 7] {
        match self.start_at {
            WeekStart::Sunday => ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"],
            WeekStart::Monday => ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
        }
    }

    pub fn title(&self) -> String {
        self.first.strftime("%B %Y").to_string()
    }

    pub fn prev(&self) -> Self {
        Self {
            first: self.first.yesterday().unwrap().first_of_month(),
            start_at: WeekStart::Monday,
        }
    }

    pub fn next(&self) -> Self {
        Self {
            first: self.first.last_of_month().tomorrow().unwrap(),
            start_at: WeekStart::Monday,
        }
    }

    pub fn cells(&self) -> Vec<CalendarCell> {
        let day = self.first.weekday();
        let offset = match self.start_at {
            WeekStart::Sunday => day.to_sunday_zero_offset(),
            WeekStart::Monday => day.to_monday_zero_offset(),
        };
        let mut vec: Vec<CalendarCell> = Vec::with_capacity(DIPLAYED_DATES as usize);
        let mut curr = self.first.checked_sub(offset.days()).unwrap();
        for _ in 0..DIPLAYED_DATES {
            vec.push(CalendarCell {
                date: curr,
                in_month: curr.month() == self.first.month(),
            });
            curr = curr.tomorrow().unwrap();
        }
        vec
    }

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
        // October 1, 2026 is a Thursday (offset 3 with Monday start)
        let past = CalendarMonth::from_month(jiff::civil::date(2026, 10, 15));
        let cells = past.cells();

        assert_eq!(cells.len(), 42);

        assert_eq!(cells[0].date, jiff::civil::date(2026, 9, 28));
        assert!(!cells[0].in_month);

        assert_eq!(cells[3].date, jiff::civil::date(2026, 10, 1));
        assert!(cells[3].in_month);

        assert_eq!(cells[33].date, jiff::civil::date(2026, 10, 31));
        assert!(cells[33].in_month);

        assert_eq!(cells[34].date, jiff::civil::date(2026, 11, 1));
        assert!(!cells[34].in_month);

        assert_eq!(cells[41].date, jiff::civil::date(2026, 11, 8));
        assert!(!cells[41].in_month);
    }
}
