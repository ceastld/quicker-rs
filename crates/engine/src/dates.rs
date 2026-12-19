use crate::{Error, Result, Value, Values, runtime::Params, value::number};
use chrono::{
    DateTime, Datelike, FixedOffset, Months, NaiveDate, NaiveDateTime, SecondsFormat, TimeDelta,
    TimeZone, Timelike, Utc,
};
use serde_json::json;

type Date = DateTime<FixedOffset>;
fn invalid() -> Error {
    Error::step("日期、格式或时间范围无效")
}
#[cfg(target_arch = "wasm32")]
unsafe extern "C" {
    fn wall_ms() -> f64;
    fn offset_minutes(ms: f64) -> i32;
}
fn now() -> i64 {
    #[cfg(target_arch = "wasm32")]
    // SAFETY: Worker 返回 Unix 毫秒数。
    unsafe {
        wall_ms() as i64
    }
    #[cfg(not(target_arch = "wasm32"))]
    Utc::now().timestamp_millis()
}
fn at(ms: i64, utc: bool) -> Result<Date> {
    let t = DateTime::<Utc>::from_timestamp_millis(ms).ok_or_else(invalid)?;
    if utc {
        return Ok(t.fixed_offset());
    }
    #[cfg(target_arch = "wasm32")]
    {
        // SAFETY: Worker 按传入时间返回本地时差，单位为分钟。
        let offset = unsafe { offset_minutes(ms as f64) };
        Ok(t.with_timezone(&FixedOffset::east_opt(offset * 60).ok_or_else(invalid)?))
    }
    #[cfg(not(target_arch = "wasm32"))]
    Ok(t.with_timezone(&chrono::Local).fixed_offset())
}
fn local(t: NaiveDateTime, utc: bool) -> Result<Date> {
    if utc {
        return Ok(t.and_utc().fixed_offset());
    }
    #[cfg(target_arch = "wasm32")]
    {
        let zone = *at(t.and_utc().timestamp_millis(), false)?.offset();
        zone.from_local_datetime(&t).single().ok_or_else(invalid)
    }
    #[cfg(not(target_arch = "wasm32"))]
    chrono::Local
        .from_local_datetime(&t)
        .earliest()
        .map(|x| x.fixed_offset())
        .ok_or_else(invalid)
}
// Quicker 中常用的数字日期格式，带引号的部分作为普通文本。
fn format_tokens(input: &str, mut token: impl FnMut(&str) -> Option<String>) -> String {
    let mut result = String::new();
    let mut rest = input;
    while let Some(c) = rest.chars().next() {
        if c == '\\' {
            rest = &rest[1..];
            if let Some(c) = rest.chars().next() {
                result.push(c);
                rest = &rest[c.len_utf8()..]
            }
        } else if c == '\'' || c == '"' {
            rest = &rest[1..];
            if let Some((body, end)) = rest.split_once(c) {
                result.push_str(body);
                rest = end
            } else {
                result.push_str(rest);
                break;
            }
        } else if let Some(k) = [
            "yyyy", "fff", "yy", "MM", "dd", "HH", "hh", "mm", "ss", "tt", "M", "d", "H", "h", "m",
            "s",
        ]
        .iter()
        .find(|k| rest.starts_with(**k))
        {
            if let Some(value) = token(k) {
                result.push_str(&value)
            } else {
                result.push_str(k)
            }
            rest = &rest[k.len()..]
        } else {
            result.push(c);
            rest = &rest[c.len_utf8()..]
        }
    }
    result
}
fn pattern(s: &str) -> String {
    format_tokens(&s.replace('%', "%%"), |k| {
        Some(
            match k {
                "yyyy" => "%Y",
                "yy" => "%y",
                "MM" => "%m",
                "M" => "%-m",
                "dd" => "%d",
                "d" => "%-d",
                "HH" => "%H",
                "H" => "%-H",
                "hh" => "%I",
                "h" => "%-I",
                "mm" => "%M",
                "m" => "%-M",
                "ss" => "%S",
                "s" => "%-S",
                "fff" => "%3f",
                "tt" => "%p",
                _ => return None,
            }
            .into(),
        )
    })
}
fn parse(s: &str, utc: bool, fmt: &str) -> Result<Date> {
    let s = s.trim();
    if fmt.is_empty()
        && let Ok(t) = DateTime::parse_from_rfc3339(s)
    {
        return at(t.timestamp_millis(), utc);
    }
    let formats = if fmt.is_empty() {
        vec![
            "%Y-%m-%d %H:%M:%S%.f".into(),
            "%Y-%m-%dT%H:%M:%S%.f".into(),
            "%Y-%m-%d %H:%M".into(),
            "%Y/%m/%d %H:%M:%S".into(),
            "%Y-%m-%d".into(),
            "%Y/%m/%d".into(),
        ]
    } else {
        vec![pattern(fmt)]
    };
    for form in formats {
        if let Ok(t) = NaiveDateTime::parse_from_str(s, &form) {
            return local(t, utc);
        }
        if !form.contains("%H")
            && !form.contains("%I")
            && let Ok(d) = NaiveDate::parse_from_str(s, &form)
        {
            return local(d.and_hms_opt(0, 0, 0).unwrap(), utc);
        }
    }
    Err(invalid())
}
fn iso(date: Date) -> String {
    date.to_utc().to_rfc3339_opts(SecondsFormat::Millis, true)
}
pub fn canonical(s: &str) -> Result<String> {
    parse(s, false, "").map(iso)
}
fn months(t: Date, n: i64, utc: bool) -> Result<Date> {
    if n == 0 {
        return Ok(t);
    }
    let m = Months::new(u32::try_from(n.unsigned_abs()).map_err(|_| invalid())?);
    let date = t.naive_local();
    local(
        if n < 0 {
            date.checked_sub_months(m)
        } else {
            date.checked_add_months(m)
        }
        .ok_or_else(invalid)?,
        utc,
    )
}
fn add(t: Date, p: &Params, utc: bool) -> Result<Date> {
    let get =
        |k: &str| -> Result<f64> { Ok(p.0.get(k).map(number).transpose()?.unwrap_or_default()) };
    let days = get("adddays")?;
    let delta = TimeDelta::try_days(days.trunc() as i64).ok_or_else(invalid)?;
    let t = if delta.is_zero() {
        t
    } else {
        local(
            t.naive_local()
                .checked_add_signed(delta)
                .ok_or_else(invalid)?,
            utc,
        )?
    };
    let seconds = days.fract() * 86400.
        + get("addhours")? * 3600.
        + get("addminutes")? * 60.
        + get("addseconds")?;
    at(
        t.timestamp_millis()
            .checked_add((seconds * 1000.).round() as i64)
            .ok_or_else(invalid)?,
        utc,
    )
}
pub fn execute(op: &str, p: &Params) -> Result<Values> {
    let utc = p.b("useutc", false)?;
    let result = if op == "getcurrenttime" {
        let source = p.s("source", "currTime");
        let raw = match source.as_str() {
            "currTime" => at(now(), utc)?,
            "fromString" => parse(&p.s("timestr", ""), utc, &p.s("inputformat", ""))?,
            "fromVar" => parse(&p.s("timevar", ""), utc, "")?,
            "fromUnixTimeStamp" | "Source_UnixTimeStampMs" => {
                let n = p
                    .s("timestampstr", "")
                    .trim()
                    .parse::<i64>()
                    .map_err(|_| invalid())?;
                at(
                    if source == "fromUnixTimeStamp" {
                        n.checked_mul(1000).ok_or_else(invalid)?
                    } else {
                        n
                    },
                    utc,
                )?
            }
            _ => return Err(Error::step("未知时间来源")),
        };
        let d = months(add(raw, p, utc)?, p.i("addmonths", 0)?, utc)?;
        let fmt = p.s("format", "yyyy-MM-dd HH:mm:ss");
        if fmt.len() > 4096 {
            return Err(invalid());
        }
        json!({"output":iso(d),"strValue":d.format(&pattern(&fmt)).to_string(),"timeStamp":d.timestamp_millis()/1000,
        "timeStampMs":d.timestamp_millis(),"year":d.year(),"month":d.month(),"day":d.day(),"hour":d.hour(),
        "minute":d.minute(),"second":d.second(),"dayOfWeek":d.weekday().num_days_from_sunday(),"dayOfYear":d.ordinal()})
    } else {
        let start = parse(&p.s("time1", ""), false, "")?;
        match p.s("type", "getdate").as_str() {
            "getdate" => {
                json!({"resultTime":iso(local(start.date_naive().and_hms_opt(0,0,0).unwrap(),false)?)})
            }
            "endtime" => {
                let t = months(
                    start,
                    p.i("addyears", 0)?.checked_mul(12).ok_or_else(invalid)?,
                    false,
                )?;
                json!({"resultTime":iso(add(months(t,p.i("addmonths",0)?,false)?,p,false)?)})
            }
            "timespan" => {
                let end = parse(&p.s("time2", ""), false, "")?;
                let ms = end.timestamp_millis() - start.timestamp_millis();
                let n = ms.unsigned_abs();
                let text = format_tokens(&p.s("formatstring", r"d\.hh\:mm\:ss"), |token| {
                    let part = match token {
                        "d" | "dd" => n / 86400000,
                        "hh" | "h" => n / 3600000 % 24,
                        "mm" | "m" => n / 60000 % 60,
                        "ss" | "s" => n / 1000 % 60,
                        "fff" => n % 1000,
                        _ => return None,
                    };
                    Some(format!("{part:0width$}", width = token.len()))
                });
                let seconds = ms as f64 / 1000.;
                json!({"totalSeconds":seconds,"totalMinutes":seconds/60.,"totalHours":seconds/3600.,"totalDays":seconds/86400.,"textValue":text})
            }
            _ => return Err(Error::step("仅支持 getdate、endtime 和 timespan")),
        }
    };
    let Value::Object(out) = result else {
        unreachable!()
    };
    Ok(out)
}
