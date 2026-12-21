use crate::model::{Providers, Source, Tokens};
use serde::Deserialize;
use std::sync::LazyLock;

// First match wins. The final, empty pattern is the provider's fallback rate.
// Rates are in USD per million tokens.
#[derive(Deserialize)]
struct Rate {
    pattern: String,
    input: f64,
    read: f64,
    output: f64,
}

static RATES: LazyLock<Providers<Vec<Rate>>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../rates.json")).expect("valid bundled rates")
});

pub fn estimate(source: Source, model: &str, t: &Tokens) -> (f64, bool) {
    let model = model.to_ascii_lowercase();
    let rate = RATES[source]
        .iter()
        .find(|r| model.contains(&r.pattern))
        .expect("each table ends in a fallback");
    let input = t.input as f64
        + 1.25 * t.write.saturating_sub(t.write_hour) as f64
        + 2.0 * t.write_hour as f64;
    let multiplier = if source == Source::Claude
        && rate.pattern == "haiku-5-5"
        && t.input.saturating_add(t.read).saturating_add(t.write) > 100_000
    {
        5.0
    } else {
        1.0
    };
    let cost = input * rate.input + t.read as f64 * rate.read + t.output as f64 * rate.output;
    (multiplier * cost / 1_000_000.0, !rate.pattern.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specific_models_and_fallback() {
        for src in crate::model::SOURCES {
            assert_eq!(RATES[src].last().unwrap().pattern, "");
        }
        let prompt = Tokens {
            input: 1_000_000,
            ..Default::default()
        };
        for (model, price) in [
            ("opus-5-5 (high)", 4.),
            ("OPUS", 5.),
            ("fable-5-2", 8.),
            ("haiku-5-5", 0.5),
        ] {
            assert_eq!(estimate(Source::Claude, model, &prompt), (price, true));
        }
        assert_eq!(
            estimate(Source::Antigravity, "gemini-hydrogen", &prompt),
            (1.5, true)
        );
        assert_eq!(estimate(Source::Claude, "new", &prompt), (4., false));
    }

    #[test]
    fn current_models_use_their_own_rates() {
        // One million tokens each of input, cached input and output.
        let t = Tokens {
            input: 1_000_000,
            read: 1_000_000,
            output: 1_000_000,
            ..Default::default()
        };
        for (source, model, price) in [
            (Source::Claude, "claude-opus-5-6 (high)", 24.2),
            (Source::Claude, "claude-sonnet-5-6", 12.1),
            (Source::Antigravity, "gemini-helium-medium", 9.075),
            (Source::Antigravity, "gemini-4-carbon-low", 24.2),
        ] {
            let (usd, known) = estimate(source, model, &t);
            assert!(known && (usd - price).abs() < 1e-9, "{model}: {usd}");
        }
    }

    #[test]
    fn tier_includes_cache_and_only_one_hour_writes_are_doubled() {
        let mut t = Tokens {
            write: 2_000_000,
            write_hour: 1_000_000,
            ..Default::default()
        };
        assert_eq!(estimate(Source::Claude, "opus-5-5", &t).0, 13.);
        t = Tokens {
            read: 100_000,
            ..Default::default()
        };
        assert_eq!(estimate(Source::Claude, "haiku-5-5", &t).0, 0.001);
        t.input = 1;
        assert!(estimate(Source::Claude, "haiku-5-5", &t).0 > 0.005);
    }
}
