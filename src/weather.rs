//! Weather from Open-Meteo: the addresses to ask, and reading the answers.
use crate::layout::Place;
use serde_json::Value;

pub const FORECAST_HOST: &str = "api.open-meteo.com";
pub const SEARCH_HOST: &str = "geocoding-api.open-meteo.com";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sky {
    Clear,
    PartlyCloudy,
    Cloudy,
    Fog,
    Rain,
    Snow,
    Thunder,
}

impl Sky {
    /// From a WMO weather code.
    fn of(code: i64) -> Self {
        match code {
            0 | 1 => Sky::Clear,
            2 => Sky::PartlyCloudy,
            45 | 48 => Sky::Fog,
            51..=67 | 80..=82 => Sky::Rain,
            71..=77 | 85 | 86 => Sky::Snow,
            95..=99 => Sky::Thunder,
            _ => Sky::Cloudy,
        }
    }
}

/// The weather at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    /// UTC, in seconds since 1970.
    pub time: i64,
    pub celsius: f64,
    pub sky: Sky,
    pub day: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Weather {
    now: Moment,
    hours: Vec<Moment>,
    /// How far the clocks at the place are ahead of UTC, in seconds.
    pub offset: i64,
}

impl Weather {
    pub fn parse(json: &[u8]) -> Result<Self, String> {
        let v: Value = serde_json::from_slice(json).map_err(|e| e.to_string())?;
        let moment = |v: [&Value; 4]| {
            Some(Moment { time: v[0].as_i64()?, celsius: v[1].as_f64()?, sky: Sky::of(v[2].as_i64()?), day: v[3].as_i64()? != 0 })
        };
        const FIELDS: [&str; 4] = ["time", "temperature_2m", "weather_code", "is_day"];
        let now = moment(FIELDS.map(|f| &v["current"][f])).ok_or("The answer has no current weather.")?;
        let count = v["hourly"]["time"].as_array().map_or(0, Vec::len);
        let hours = (0..count).filter_map(|i| moment(FIELDS.map(|f| &v["hourly"][f][i]))).collect();
        Ok(Self { now, hours, offset: v["utc_offset_seconds"].as_i64().unwrap_or(0) })
    }

    pub fn new(now: Moment, hours: Vec<Moment>, offset: i64) -> Self {
        Self { now, hours, offset }
    }

    /// The weather now. When there was no news for a while, this is what was forecast for this hour,
    /// and None once the forecast has run out.
    pub fn at(&self, time: i64) -> Option<Moment> {
        if time - self.now.time < 5400 {
            return Some(self.now);
        }
        self.hours.iter().rfind(|h| h.time <= time).filter(|h| time - h.time < 5400).copied()
    }

    /// The hours after this one.
    pub fn next(&self, time: i64) -> impl Iterator<Item = &Moment> {
        self.hours.iter().filter(move |h| h.time > time)
    }
}

/// `36°`
pub fn degrees(celsius: f64, in_celsius: bool) -> String {
    let v = if in_celsius { celsius } else { celsius * 1.8 + 32.0 };
    // Avoids "-0°".
    format!("{}°", v.round() as i64)
}

/// The path to ask for a forecast. Two decimals are about a kilometer, which is as fine as the
/// forecast is, and tells no more than needed.
pub fn forecast_path(p: &Place) -> String {
    let fields = "temperature_2m,weather_code,is_day";
    format!(
        "/v1/forecast?latitude={:.2}&longitude={:.2}&current={fields}&hourly={fields}&forecast_hours=36&timeformat=unixtime&timezone=auto",
        p.latitude, p.longitude
    )
}

/// One way to read what somebody typed: the name of a town, and what has to be true of it, such as
/// its state or country.
#[derive(Clone, Debug, PartialEq)]
pub struct Search {
    name: String,
    wanted: Vec<String>,
}

/// The ways to read a town, best first. "Boulder, Colorado", "Boulder CO 80302" and "80302" all
/// lead to the same place. The service itself only knows names and postal codes.
pub fn searches(typed: &str) -> Vec<Search> {
    let digits = |w: &&str| w.len() >= 5 && w.bytes().all(|b| b.is_ascii_digit() || b == b'-');
    let without_code = |s: &str| s.split_whitespace().filter(|w| !digits(w)).collect::<Vec<_>>().join(" ");
    let mut parts: Vec<String> = typed.split(',').map(without_code).filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        let code = typed.replace(',', " ").trim().to_string();
        return if code.is_empty() { Vec::new() } else { vec![Search { name: code, wanted: Vec::new() }] };
    }
    let first = parts.remove(0);
    let wanted: Vec<String> = parts.iter().map(|p| p.to_lowercase()).collect();
    let whole = Search { name: first.clone(), wanted: wanted.clone() };
    let words: Vec<&str> = first.split(' ').collect();
    // Without a comma, the last words may be the state or country.
    let split = (1..words.len().min(4)).map(|n| {
        let (name, region) = words.split_at(words.len() - n);
        let mut wanted = wanted.clone();
        wanted.insert(0, region.join(" ").to_lowercase());
        Search { name: name.join(" "), wanted }
    });
    let is_state = |s: &Search| {
        let w = s.wanted[0].as_str();
        ["us", "usa", "uk"].contains(&w) || STATES.iter().any(|(short, long)| w == *short || w == *long)
    };
    let (mut out, rest): (Vec<_>, Vec<_>) = split.partition(is_state);
    // "West Virginia" before "Virginia".
    out.reverse();
    out.push(whole);
    out.extend(rest);
    out
}

/// The path to search for a town.
pub fn search_path(search: &Search) -> String {
    let mut out = String::from("/v1/search?count=50&language=en&format=json&name=");
    for b in search.name.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out += &format!("%{b:02X}");
        }
    }
    out
}

/// Picks the town that was searched for. The answer lists the best known places first, among them
/// hills and airports with a similar name.
pub fn pick_place(json: &[u8], search: &Search) -> Result<Option<Place>, String> {
    let v: Value = serde_json::from_slice(json).map_err(|e| e.to_string())?;
    let text = |r: &Value, key: &str| r[key].as_str().unwrap_or("").to_string();
    let is_town = |r: &&Value| r["feature_code"].as_str().is_none_or(|c| c.starts_with("PPL"));
    let fits = |r: &&Value| {
        let names = ["admin1", "admin2", "admin3", "country", "country_code"].map(|k| text(r, k).to_lowercase());
        search.wanted.iter().all(|w| {
            let us = r["country_code"] == "US";
            let state = STATES.iter().find(|s| us && s.0 == w).map(|s| s.1);
            let short = match w.as_str() {
                "uk" => "gb",
                "usa" => "us",
                w => w,
            };
            names.iter().any(|n| n == short || Some(n.as_str()) == state)
        })
    };
    let place = |r: &Value| {
        let region: Vec<String> = [text(r, "admin1"), text(r, "country")].into_iter().filter(|s| !s.is_empty()).collect();
        Some(Place {
            name: text(r, "name"),
            region: region.join(", "),
            latitude: r["latitude"].as_f64()?,
            longitude: r["longitude"].as_f64()?,
        })
    };
    Ok(v["results"].as_array().and_then(|all| all.iter().filter(is_town).filter(fits).find_map(place)))
}

const STATES: [(&str, &str); 51] = [
    ("al", "alabama"), ("ak", "alaska"), ("az", "arizona"), ("ar", "arkansas"), ("ca", "california"),
    ("co", "colorado"), ("ct", "connecticut"), ("de", "delaware"), ("dc", "district of columbia"), ("fl", "florida"),
    ("ga", "georgia"), ("hi", "hawaii"), ("id", "idaho"), ("il", "illinois"), ("in", "indiana"), ("ia", "iowa"),
    ("ks", "kansas"), ("ky", "kentucky"), ("la", "louisiana"), ("me", "maine"), ("md", "maryland"),
    ("ma", "massachusetts"), ("mi", "michigan"), ("mn", "minnesota"), ("ms", "mississippi"), ("mo", "missouri"),
    ("mt", "montana"), ("ne", "nebraska"), ("nv", "nevada"), ("nh", "new hampshire"), ("nj", "new jersey"),
    ("nm", "new mexico"), ("ny", "new york"), ("nc", "north carolina"), ("nd", "north dakota"), ("oh", "ohio"),
    ("ok", "oklahoma"), ("or", "oregon"), ("pa", "pennsylvania"), ("ri", "rhode island"), ("sc", "south carolina"),
    ("sd", "south dakota"), ("tn", "tennessee"), ("tx", "texas"), ("ut", "utah"), ("vt", "vermont"), ("va", "virginia"),
    ("wa", "washington"), ("wv", "west virginia"), ("wi", "wisconsin"), ("wy", "wyoming"),
];

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = r#"{"utc_offset_seconds":-18000,
        "current":{"time":1798472700,"interval":900,"temperature_2m":2.2,"weather_code":2,"is_day":1},
        "hourly":{"time":[1798470000,1798473600,1798477200],"temperature_2m":[2.0,2.8,null],
                  "weather_code":[2,3,3],"is_day":[1,1,0]}}"#;

    #[test]
    fn reads_a_forecast() {
        let w = Weather::parse(ANSWER.as_bytes()).unwrap();
        assert_eq!((w.now.sky, w.now.day, w.offset), (Sky::PartlyCloudy, true, -18000));
        assert_eq!(degrees(w.now.celsius, false), "36°");
        // An hour without a temperature is left out.
        assert_eq!(w.hours.len(), 2);
        assert_eq!(w.next(1798472700).count(), 1);
        assert_eq!(w.at(1798472800), Some(w.now));
        // Without news, the forecast takes over, until it ends.
        assert_eq!(w.at(1798478500).unwrap().celsius, 2.8);
        assert_eq!(w.at(1798498500), None);
        assert!(Weather::parse(br#"{"error":true,"reason":"x"}"#).is_err());
        assert_eq!(degrees(-0.2, true), "0°");
    }

    #[test]
    fn finds_the_right_town() {
        let json = r#"{"results":[
            {"name":"Birmingham","latitude":52.48,"longitude":-1.9,"country_code":"GB","admin1":"England","country":"United Kingdom"},
            {"name":"Birmingham","latitude":33.52,"longitude":-86.8,"country_code":"US","admin1":"Alabama","country":"United States"}]}"#;
        let pick = |q| searches(q).iter().find_map(|s| pick_place(json.as_bytes(), s).unwrap()).map(|p| p.region);
        assert_eq!(pick("Birmingham").unwrap(), "England, United Kingdom");
        for q in ["Birmingham, AL", "birmingham, Alabama, US", "Birmingham, usa", "Birmingham AL", "Birmingham, AL 35203", "birmingham alabama"] {
            assert_eq!(pick(q).unwrap(), "Alabama, United States", "{q}");
        }
        assert!(pick("Birmingham, UK").is_some());
        assert_eq!(pick("Birmingham, Texas"), None);
        assert_eq!(pick_place(b"{}", &searches("Nowhere")[0]), Ok(None));
        assert!(search_path(&searches("São Paulo, Brazil")[0]).ends_with("name=S%C3%A3o%20Paulo"));
        // A hill is not a town.
        let hill = r#"{"results":[{"name":"Boulder Col","latitude":1.0,"longitude":2.0,"feature_code":"PASS"}]}"#;
        assert_eq!(pick_place(hill.as_bytes(), &searches("Boulder")[0]), Ok(None));
    }

    #[test]
    fn reads_what_people_type() {
        let names = |q: &str| searches(q).into_iter().map(|s| format!("{}|{}", s.name, s.wanted.join("|"))).collect::<Vec<_>>();
        assert_eq!(names("Boulder, CO 80302"), ["Boulder|co"]);
        assert_eq!(names(" 80302 "), ["80302|"]);
        assert_eq!(names("Boulder CO"), ["Boulder|co", "Boulder CO|"]);
        assert_eq!(names("Charleston West Virginia")[0], "Charleston|west virginia");
        assert_eq!(names("New York City")[0], "New York City|");
        assert_eq!(names("Toronto Canada"), ["Toronto Canada|", "Toronto|canada"]);
        assert!(names(" , ").is_empty());
    }
}
