use tokio::time::{Duration, Instant};
use chrono::prelude::*;
use std::str::FromStr;
use regex::Regex;
use std::fmt::Display;
use crate::Fmt;

#[derive(Debug)]
pub struct Time {
    day: Option<u32>,
    month: Option<u32>,
    hour: u32,
    minute: u32,
    second: Option<u32>,
}

impl Time {
    pub fn to_duration_from_now(&self) -> Result<Duration, &'static str> {
        let now = Local::now();
        let year = now.year();
        let day = self.day.unwrap_or(now.day());
        let month = self.month.unwrap_or(now.month());
        let second = self.second.unwrap_or(0); // Default to 0 if not provided

        let local_time_constr = |y, m, d, h, min, sec| {
            let tm = Local.with_ymd_and_hms(y, m, d, h, min, sec);
            if chrono::LocalResult::<DateTime<chrono::Local>>::None == tm {
                Err("Could not construct time")
            } else {
                Ok(tm.unwrap())
            }
        };

        let dt = local_time_constr(year, month, day, self.hour, self.minute, second)?;
        let dt = (dt - Local::now()).num_seconds();
        let dt = if dt < 0 {
            let yr_plus_one = local_time_constr(year + 1, month, day, self.hour, self.minute, second)?;
            if self.day.is_none() {
                dt + 3600*24
            } else if self.month.is_none() {
                (local_time_constr(year, month + 1, day, self.hour, self.minute, second)
                        .unwrap_or(yr_plus_one) - Local::now()).num_seconds()
            } else {
                (yr_plus_one - Local::now()).num_seconds()
            }
        } else {
            dt
        };
        if dt < 0 {
            Err("Negative duration")
        } else {
            Ok(Duration::from_secs(dt.try_into().unwrap()))
        }
    }
}

impl FromStr for Time {
    type Err = &'static str;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        // Define the regex pattern
        let re = Regex::new(r"^(?:(?:(\d{1,2})\.)?(\d{1,2})_)?(\d{1,2}):(\d{1,2})(?::(\d{1,2}))?$").unwrap();
        // Match the input string against the regex
        if let Some(caps) = re.captures(s) {
            let month = caps.get(1).map(|m| m.as_str().parse::<u32>().unwrap());
            let day = caps.get(2).map(|m| m.as_str().parse::<u32>().unwrap());
            let hour = caps[3].parse::<u32>().map_err(|_| "Invalid hour")?;
            let minute = caps[4].parse::<u32>().map_err(|_| "Invalid minute")?;
            let second = caps.get(5).map(|m| m.as_str().parse::<u32>().unwrap());

            Ok(Time { day, month, hour, minute, second })
        } else {
            Err("Invalid time format")
        }
    }
}

pub fn timestamp_to_string(ts: i64) -> String {
    match Local.timestamp_opt(ts, 0) {
        chrono::LocalResult::None => "*died*".to_string(),
        time => time.unwrap().format("%Y-%m-%d %H:%M:%S").to_string(),
    }
}

impl Display for Fmt<Instant> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> Result<(), std::fmt::Error> {
        formatter.write_fmt(format_args!("{}", (Local::now() + (self.0 - Instant::now())).format("%Y-%m-%d %H:%M:%S")))?;
        Ok(())
    }
}

impl Display for Fmt<Duration> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> Result<(), std::fmt::Error> {
        let s = self.0.as_secs();
        let (w, d, h, m, s) = (
            s / (7*24*3600),
            (s / (24*3600)) % 7,
            (s / 3600) % 24,
            (s / 60) % 60,
            s % 60);
        let mut result = vec![];
        if w > 0 { result.push(format!("{w} wks")); }
        if d > 0 { result.push(format!("{d} dys")); }
        if h > 0 { result.push(format!("{h} hrs")); }
        if m > 0 { result.push(format!("{m} min")); }
        if s > 0 { result.push(format!("{s} secs")); }
        formatter.write_str(&result.join(" "))
    }
}

pub fn timestamp_to_instant(ts: i64) -> Instant {
    let s = ts - Local::now().timestamp();
    if s > 0 {
        Instant::now() + Duration::from_secs(s as u64)
    } else {
        Instant::now()
    }
}

pub fn instant_to_timestamp(i: Instant) -> i64 {
    Local::now().timestamp() + ((i - Instant::now()).as_secs() as i64)
}

pub fn parse_duration(duration: &str) -> Option<Duration> {
    let mut d = Duration::ZERO;
    let parts: Vec<_> = duration.split_inclusive(|x: char| !x.is_digit(10)).collect();
    if parts.is_empty() {
        return None
    }
    for part in parts {
        let (num, suffix) = part.split_at(part.len() - 1);
        let num = num.parse();
        if num.is_err() {
            return None
        }
        let num = num.unwrap();
        match suffix {
            "s" => d += Duration::from_secs(num),
            "m" => d += Duration::from_secs(num * 60),
            "h" => d += Duration::from_secs(num * 60 * 60),
            "d" => d += Duration::from_secs(num * 60 * 60 * 24),
            "w" => d += Duration::from_secs(num * 60 * 60 * 24 * 7),
            &_ => return None
        }
    }
    Some(d)
}
