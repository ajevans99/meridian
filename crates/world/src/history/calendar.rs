//! Day zero is 2024-01-01T00:00:00Z. All service times are fixed in UTC.
//! Keep 2025 dates valid for advance purchases beyond the reporting window.
pub(super) fn parts(day: i32) -> (u32, u32, u32) {
    let (year, mut offset) = if day < 0 {
        (2023, day + 365)
    } else if day < 366 {
        (2024, day)
    } else {
        (2025, day - 366)
    };
    let days = [
        31,
        if year == 2024 { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    for (i, n) in days.into_iter().enumerate() {
        if offset < n {
            return (year, i as u32 + 1, (offset + 1) as u32);
        }
        offset -= n;
    }
    unreachable!("only 2023–2025 dates in the fixture")
}

pub fn date(day: i32) -> String {
    let (y, m, d) = parts(day);
    format!("{y:04}-{m:02}-{d:02}")
}

pub(super) fn intensity(day: i32) -> u64 {
    match parts(day) {
        (_, 11, 21..=29) | (_, 12, 15..=31) => 260,
        (_, 6..=8, _) => 135,
        _ => 100,
    }
}
