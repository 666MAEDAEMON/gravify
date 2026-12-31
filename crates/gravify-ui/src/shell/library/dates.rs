use super::*;

fn parts(s: &str) -> Option<(i64, usize, i64)> {
    let year = s.get(..4)?.parse().ok()?;
    let month = s.get(5..7)?.parse().ok()?;
    let day = s.get(8..10)?.parse().ok()?;
    ((1..=12).contains(&month) && (1..=31).contains(&day)).then_some((year, month, day))
}

pub(super) fn group(item: &Item, order: Sort) -> Option<String> {
    let date = match order {
        Sort::Alphabetical => return item.name.chars().next().map(|c| c.to_uppercase().collect()),
        Sort::Creator => return item.subtitle.chars().next().map(|c| c.to_uppercase().collect()),
        Sort::Custom => return None,
        Sort::Recents => item.played_at.as_ref().or(item.added_at.as_ref()),
        Sort::RecentlyAdded => item.added_at.as_ref(),
    }?;
    let (year, month, _) = parts(date)?;
    Some(crate::words::calendar(month - 1, None, Some(&year.to_string())))
}

pub(super) fn relative(date: Option<&str>, now: i64) -> String {
    let Some((year, month, day)) = date.and_then(parts) else { return String::new() };
    let y = year - 1;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let jan = 365 * y + y / 4 - y / 100 + y / 400 - 719162;
    let days = jan + [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334][month - 1] + day - 1
        + i64::from(leap && month > 2);
    let age = (now - days).max(0) as u64;
    match age {
        0 => t("Today").into(),
        1 => t("Yesterday").into(),
        2..=6 => count("{0} day ago", "{0} days ago", age),
        7..=29 => count("{0} week ago", "{0} weeks ago", age / 7),
        30..=364 => count("{0} month ago", "{0} months ago", age / 30),
        _ => count("{0} year ago", "{0} years ago", age / 365),
    }
}

#[test]
fn utc_leap_day() {
    assert_eq!(relative(Some("2024-02-29T22:15:00Z"), 19783), "Yesterday");
    assert!(relative(None, 0).is_empty());
}
