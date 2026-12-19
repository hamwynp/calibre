//! Gregorian -> Jalali (Shamsi), the jalaali-js algorithm.

use crate::dates::Dt;
use chrono::Datelike;

pub fn to_jalali(gy: i64, gm: i64, gd: i64) -> (i64, i64, i64) {
    let div = |a: i64, b: i64| a.div_euclid(b);
    const GDM: [i64; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let gy2 = if gm > 2 { gy + 1 } else { gy };
    let mut days = 355666 + 365 * gy + div(gy2 + 3, 4) - div(gy2 + 99, 100) + div(gy2 + 399, 400) + gd + GDM[(gm - 1) as usize];
    let mut jy = -1595 + 33 * div(days, 12053);
    days %= 12053;
    jy += 4 * div(days, 1461);
    days %= 1461;
    if days > 365 {
        jy += div(days - 1, 365);
        days = (days - 1) % 365;
    }
    let (jm, jd) = if days < 186 { (1 + div(days, 31), 1 + days % 31) } else { (7 + div(days - 186, 30), 1 + (days - 186) % 30) };
    (jy, jm, jd)
}

pub const PERSIAN_MONTHS: [&str; 13] = ["", "Farvardin", "Ordibehesht", "Khordad", "Tir", "Mordad", "Shahrivar", "Mehr", "Aban", "Azar", "Dey", "Bahman", "Esfand"];

pub fn jalali_of(d: Dt) -> (i64, i64, i64) {
    to_jalali(d.year() as i64, d.month() as i64, d.day() as i64)
}

/// "Aban–Azar" for the Jalali month(s) between two dates; with `with_year` "Aban–Azar 1405", or
/// "Esfand 1404–Farvardin 1405" across Nowruz.
pub fn jalali_month_label(first: Dt, last: Dt, with_year: bool) -> String {
    let (ay, am, _) = jalali_of(first);
    let (by, bm, _) = jalali_of(last);
    let (a, b) = (PERSIAN_MONTHS[am as usize], PERSIAN_MONTHS[bm as usize]);
    let months = if am == bm { a.to_string() } else { format!("{a}–{b}") };
    if !with_year {
        return months;
    }
    if ay != by {
        return format!("{a} {ay}–{b} {by}");
    }
    format!("{months} {by}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dates::local;

    #[test]
    fn converts() {
        assert_eq!(to_jalali(2026, 3, 21), (1405, 1, 1));
        assert_eq!(to_jalali(2026, 12, 21), (1405, 9, 30));
        assert_eq!(jalali_month_label(local(2026, 12, 20, 0, 0), local(2026, 12, 26, 0, 0), true), "Azar–Dey 1405");
    }
}
