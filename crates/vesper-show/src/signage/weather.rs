//! The weather as the slides show it (the server reads it).

use std::time::Duration;

/// The credit shown with the weather.
pub const CREDIT: &str = "Weather data by Open-Meteo.com";

/// A forecast older than this isn't shown.
pub const STALE: Duration = Duration::from_secs(6 * 3600);

/// A WMO weather code in words.
pub fn summary(code: i32) -> &'static str {
    match code {
        0 => "Clear",
        1 => "Mainly clear",
        2 => "Partly cloudy",
        3 => "Overcast",
        45 => "Fog",
        48 => "Freezing fog",
        51 => "Light drizzle",
        53 => "Drizzle",
        55 => "Heavy drizzle",
        56 | 57 => "Freezing drizzle",
        61 => "Light rain",
        63 => "Rain",
        65 => "Heavy rain",
        66 | 67 => "Freezing rain",
        71 => "Light snow",
        73 => "Snow",
        75 => "Heavy snow",
        77 => "Snow grains",
        80 => "Light showers",
        81 => "Showers",
        82 => "Heavy showers",
        85 => "Snow showers",
        86 => "Heavy snow showers",
        95 => "Thunderstorm",
        96 | 99 => "Thunderstorm with hail",
        _ => "",
    }
}

/// A WMO weather code's icon name (`day`: the sun is up; at night clear skies show the
/// moon). `""`: an unknown code.
pub fn icon(code: i32, day: bool) -> &'static str {
    match code {
        0 | 1 if day => "clear",
        0 | 1 => "clear-night",
        2 if day => "partly-cloudy",
        2 => "partly-cloudy-night",
        3 => "cloudy",
        45 | 48 => "fog",
        51 | 53 | 55 => "drizzle",
        61 | 63 | 65 | 80..=82 => "rain",
        56 | 57 | 66 | 67 => "freezing-rain",
        71 | 73 | 75 | 77 | 85 | 86 => "snow",
        95 | 96 | 99 => "thunderstorm",
        _ => "",
    }
}

/// Every icon name [`icon`] gives.
pub const ICONS: [&str; 11] = [
    "clear",
    "clear-night",
    "partly-cloudy",
    "partly-cloudy-night",
    "cloudy",
    "fog",
    "drizzle",
    "rain",
    "freezing-rain",
    "snow",
    "thunderstorm",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wmo_codes_in_words_and_icons() {
        let cases = [
            (0, "Clear", "clear"),
            (1, "Mainly clear", "clear"),
            (2, "Partly cloudy", "partly-cloudy"),
            (3, "Overcast", "cloudy"),
            (45, "Fog", "fog"),
            (48, "Freezing fog", "fog"),
            (51, "Light drizzle", "drizzle"),
            (55, "Heavy drizzle", "drizzle"),
            (57, "Freezing drizzle", "freezing-rain"),
            (61, "Light rain", "rain"),
            (63, "Rain", "rain"),
            (65, "Heavy rain", "rain"),
            (66, "Freezing rain", "freezing-rain"),
            (71, "Light snow", "snow"),
            (75, "Heavy snow", "snow"),
            (77, "Snow grains", "snow"),
            (80, "Light showers", "rain"),
            (82, "Heavy showers", "rain"),
            (85, "Snow showers", "snow"),
            (95, "Thunderstorm", "thunderstorm"),
            (99, "Thunderstorm with hail", "thunderstorm"),
        ];
        for (code, words, name) in cases {
            assert_eq!((summary(code), icon(code, true)), (words, name), "{code}");
            assert!(ICONS.contains(&icon(code, false)), "{code}");
        }
        assert_eq!(icon(2, false), "partly-cloudy-night");
        assert_eq!(icon(3, false), "cloudy");
        for unknown in [-1, 4, 50, 100] {
            assert_eq!((summary(unknown), icon(unknown, true)), ("", ""));
        }
    }
}
