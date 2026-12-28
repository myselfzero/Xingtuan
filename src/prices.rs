use crate::parser::Usage;
use chrono::{Datelike, Timelike};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Rate {
    pub currency: String,
    pub input: f64,
    pub output: f64,
    pub read: f64,
    pub write: f64,
}
pub type Rates = BTreeMap<String, Rate>;
impl Rate {
    pub fn valid(&self) -> bool {
        matches!(self.currency.as_str(), "USD" | "CNY")
            && [self.input, self.output, self.read, self.write]
                .iter()
                .all(|v| v.is_finite() && (0.0..=1_000_000.0).contains(v))
    }
}
pub fn defaults() -> Rates {
    let mut out = Rates::new();
    let mut add = |models: &str, i, o, r, w| {
        for m in models.split_whitespace() {
            out.insert(
                m.into(),
                Rate {
                    currency: if m.starts_with("deepseek") {
                        "CNY"
                    } else {
                        "USD"
                    }
                    .into(),
                    input: i,
                    output: o,
                    read: r,
                    write: w,
                },
            );
        }
    };
    add("gpt-6.3-astra gpt-6.2-astra", 8., 40., 0.4, 10.);
    add("gpt-6.2-sol gpt-6.1-sol", 2., 10., 0.1, 2.5);
    add("gpt-6.1-terra", 1., 5., 0.05, 1.25);
    add("gpt-6-luna", 0.1, 0.5, 0.01, 0.125);
    add("gpt-6-astra", 10., 50., 1., 12.5);
    add("gpt-6-sol", 2., 10., 0.2, 2.5);
    add("gpt-5.5", 5., 30., 0.5, 5.);
    add("gpt-5.4", 2.5, 15., 0.25, 2.5);
    add("gpt-5.4-mini", 0.75, 4.5, 0.075, 0.75);
    add("claude-opus-5-6 claude-opus-5-5", 4., 20., 0.2, 5.);
    add("claude-sonnet-5-6 claude-sonnet-5-5", 2., 10., 0.1, 2.5);
    add("claude-haiku-5-5", 0.1, 0.5, 0.01, 0.125);
    add(
        "claude-opus-4-8 claude-opus-4-7 claude-opus-4-6",
        5.,
        25.,
        0.5,
        6.25,
    );
    add("claude-sonnet-4-6 claude-sonnet-4-5", 3., 15., 0.3, 3.75);
    add("claude-haiku-4-5", 1., 5., 0.1, 1.25);
    add(
        "deepseek-flash deepseek-v4-flash deepseek-v4.1-flash",
        1.,
        4.,
        0.02,
        1.,
    );
    add("deepseek-v4-pro", 4.5, 13.5, 0.15, 4.5);
    add("grok-4.7 grok-4.6", 2., 6., 0.5, 2.);
    add("grok-4.5", 2., 6., 0.3, 2.);
    add("grok-4.3", 1.25, 2.5, 0.2, 1.25);
    add("gemini-4-neon", 3., 15., 0.15, 3.);
    add("gemini-4-hydrogen", 1.5, 7.5, 0.075, 1.5);
    add("gemini-4-carbon", 4., 20., 0.2, 4.);
    out
}
pub fn estimate(
    base: &Rates,
    custom: &Rates,
    model: &str,
    u: &Usage,
    at: i64,
) -> Option<(bool, f64)> {
    let model_id = model.rsplit('/').next()?;
    let alias = if model_id.starts_with("claude-")
        && model
            .rsplit('-')
            .next()
            .is_some_and(|s| s.len() == 8 && s.parse::<u32>().is_ok())
    {
        model_id.rsplit_once('-')?.0
    } else {
        match model_id {
            "deepseek-v4.1-flash-1017" | "deepseek-v4.1-flash-sg" => "deepseek-v4.1-flash",
            "claude-haiku-5.5" => "claude-haiku-5-5",
            "gemini-4-hydrogen-tiered-high" => "gemini-4-hydrogen",
            "claude-opus-5-5-high" => "claude-opus-5-5",
            other => other,
        }
    };
    let manual = custom.get(model).or_else(|| custom.get(alias));
    let r = manual.or_else(|| base.get(alias))?;
    let input = u.input + u.read + u.write;
    let mut price = (u.input as f64 * r.input
        + u.read as f64 * r.read
        + u.write as f64 * r.write
        + u.output as f64 * r.output)
        / 1e6;
    if manual.is_none() {
        if alias.starts_with("deepseek") {
            let dt = chrono::DateTime::from_timestamp_millis(at)?
                .with_timezone(&chrono::FixedOffset::east_opt(28800)?);
            if dt.weekday().number_from_monday() <= 5 && matches!(dt.hour(),9..=11|14..=17) {
                price *= 2.
            }
        } else if alias.starts_with("grok-") && input >= 200000 {
            price *= 2.;
        } else if alias == "claude-haiku-5-5" && input > 100000 {
            price *= 5.;
        } else if (alias.starts_with("gpt-6") || matches!(alias, "gpt-5.4" | "gpt-5.5"))
            && input > 272000
        {
            price = price * 2. - 0.5 * u.output as f64 * r.output / 1e6;
        }
    }
    Some((r.currency == "CNY", price))
}
