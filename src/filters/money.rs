//! Shopify money filters (`money`, `money_with_currency`, `money_without_currency`,
//! `money_without_trailing_zeros`) and `MoneyOptions`/`MoneyCurrency`, mirroring
//! Fluid v3 `MoneyFilters`, `MoneyOptions`, and `MoneyFormatTemplate`.

use crate::context::TemplateContext;
use crate::error::Result;
use crate::filters::{arity, FilterArgs, FilterRegistry};
use crate::value::Value;
use rust_decimal::Decimal;
use std::collections::HashMap;

const FALLBACK_CURRENCY: &str = "USD";

/// Currency definition used by `MoneyOptions` and the money filters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoneyCurrency {
    pub code: String,
    pub symbol: String,
    pub decimal_digits: usize,
}

impl MoneyCurrency {
    pub fn new(code: impl Into<String>, symbol: impl Into<String>, decimal_digits: usize) -> Self {
        MoneyCurrency {
            code: code.into().to_uppercase(),
            symbol: symbol.into(),
            decimal_digits,
        }
    }

    pub fn with_default_digits(code: impl Into<String>, symbol: impl Into<String>) -> Self {
        Self::new(code, symbol, 2)
    }
}

/// Configuration for the opt-in Shopify money filters (`TemplateOptions.money`).
#[derive(Debug, Clone)]
pub struct MoneyOptions {
    /// When true, input values are treated as cents and divided by 100 (Shopify convention).
    pub amounts_in_cents: bool,
    /// ISO 4217 currency code (e.g. `"EUR"`). Defaults to `"USD"`.
    pub currency: Option<String>,
    /// Format template for `money` and `money_without_trailing_zeros`, e.g. `"${{amount}}"`.
    pub money_format: Option<String>,
    /// Format template for `money_with_currency`, e.g. `"${{amount}} {{currency}}"`.
    pub money_with_currency_format: Option<String>,
    /// Known currencies keyed by uppercase ISO 4217 code.
    pub currencies: HashMap<String, MoneyCurrency>,
}

impl Default for MoneyOptions {
    fn default() -> Self {
        MoneyOptions {
            amounts_in_cents: false,
            currency: None,
            money_format: None,
            money_with_currency_format: None,
            currencies: default_currencies(),
        }
    }
}

impl MoneyOptions {
    /// Adds or replaces a currency definition.
    pub fn with_currency(mut self, currency: MoneyCurrency) -> Self {
        self.currencies.insert(currency.code.to_uppercase(), currency);
        self
    }

    fn lookup_currency(&self, code: &str) -> MoneyCurrency {
        if let Some(c) = self.currencies.get(&code.to_uppercase()) {
            return c.clone();
        }
        MoneyCurrency {
            code: code.to_string(),
            symbol: code.to_string(),
            decimal_digits: 2,
        }
    }
}

fn default_currencies() -> HashMap<String, MoneyCurrency> {
    let list = [
        ("AED", "د.إ", 2),
        ("ARS", "$", 2),
        ("AUD", "$", 2),
        ("BGN", "лв", 2),
        ("BRL", "R$", 2),
        ("CAD", "$", 2),
        ("CHF", "CHF", 2),
        ("CLP", "$", 0),
        ("CNY", "¥", 2),
        ("COP", "$", 2),
        ("CZK", "Kč", 2),
        ("DKK", "kr", 2),
        ("EGP", "£", 2),
        ("EUR", "€", 2),
        ("GBP", "£", 2),
        ("HKD", "$", 2),
        ("HUF", "Ft", 2),
        ("IDR", "Rp", 2),
        ("ILS", "₪", 2),
        ("INR", "₹", 2),
        ("ISK", "kr", 0),
        ("JPY", "¥", 0),
        ("KRW", "₩", 0),
        ("KWD", "د.ك", 3),
        ("MAD", "د.م.", 2),
        ("MXN", "$", 2),
        ("MYR", "RM", 2),
        ("NGN", "₦", 2),
        ("NOK", "kr", 2),
        ("NZD", "$", 2),
        ("PEN", "S/", 2),
        ("PHP", "₱", 2),
        ("PKR", "₨", 2),
        ("PLN", "zł", 2),
        ("RON", "lei", 2),
        ("RUB", "₽", 2),
        ("SAR", "﷼", 2),
        ("SEK", "kr", 2),
        ("SGD", "$", 2),
        ("THB", "฿", 2),
        ("TRY", "₺", 2),
        ("TWD", "$", 2),
        ("UAH", "₴", 2),
        ("USD", "$", 2),
        ("VND", "₫", 0),
        ("ZAR", "R", 2),
    ];
    let mut map = HashMap::with_capacity(list.len());
    for (code, symbol, digits) in list {
        map.insert(
            code.to_string(),
            MoneyCurrency {
                code: code.to_string(),
                symbol: symbol.to_string(),
                decimal_digits: digits,
            },
        );
    }
    map
}

#[derive(Clone, Copy)]
enum MoneyStyle {
    Money,
    WithCurrency,
    WithoutCurrency,
    WithoutTrailingZeros,
}

/// Registers `money`, `money_with_currency`, `money_without_currency`, and
/// `money_without_trailing_zeros`.
pub fn register(registry: &mut FilterRegistry) {
    registry.register("money", |input, args, ctx| {
        format_money(input, args, ctx, "money", MoneyStyle::Money)
    });
    registry.register("money_with_currency", |input, args, ctx| {
        format_money(input, args, ctx, "money_with_currency", MoneyStyle::WithCurrency)
    });
    registry.register("money_without_currency", |input, args, ctx| {
        format_money(input, args, ctx, "money_without_currency", MoneyStyle::WithoutCurrency)
    });
    registry.register("money_without_trailing_zeros", |input, args, ctx| {
        format_money(
            input,
            args,
            ctx,
            "money_without_trailing_zeros",
            MoneyStyle::WithoutTrailingZeros,
        )
    });
}

fn format_money(
    input: &Value,
    args: &FilterArgs,
    ctx: &mut TemplateContext,
    filter_name: &str,
    style: MoneyStyle,
) -> Result<Value> {
    arity(filter_name, args, 0, 1)?;

    if input.is_nil() || matches!(input, Value::Blank | Value::Empty) {
        return Ok(Value::str(""));
    }

    let options = &ctx.options.money;
    let mut amount = input.to_number().to_decimal();
    if options.amounts_in_cents {
        amount /= Decimal::from(100);
    }

    let currency = resolve_currency(args, options);

    let formatted = match style {
        MoneyStyle::WithoutCurrency => {
            format_grouped_number(amount, ",", ".", currency.decimal_digits)
        }
        MoneyStyle::WithoutTrailingZeros => {
            let rounded = round_away_from_zero(amount, currency.decimal_digits);
            let no_decimals = rounded.fract().is_zero();
            format_amount(rounded, &currency, options.money_format.as_deref(), no_decimals)
        }
        MoneyStyle::WithCurrency => {
            if let Some(ref fmt) = options.money_with_currency_format {
                render_money_format(fmt, amount, &currency, false)
            } else {
                let money = format_amount(amount, &currency, options.money_format.as_deref(), false);
                format!("{money} {}", currency.code)
            }
        }
        MoneyStyle::Money => {
            format_amount(amount, &currency, options.money_format.as_deref(), false)
        }
    };

    Ok(Value::str(formatted))
}

fn resolve_currency(args: &FilterArgs, options: &MoneyOptions) -> MoneyCurrency {
    let arg = match args.named("currency") {
        Some(v) if !v.is_nil() => v,
        _ => args.at(0),
    };
    let arg_code = if arg.is_nil() {
        None
    } else {
        let s = arg.to_string_value();
        if s.is_empty() { None } else { Some(s) }
    };

    let code = arg_code
        .or_else(|| options.currency.clone().filter(|s| !s.is_empty()))
        .unwrap_or_else(|| FALLBACK_CURRENCY.to_string());

    options.lookup_currency(&code)
}

fn format_amount(
    amount: Decimal,
    currency: &MoneyCurrency,
    format: Option<&str>,
    no_decimals: bool,
) -> String {
    if let Some(fmt) = format {
        return render_money_format(fmt, amount, currency, no_decimals);
    }
    let digits = if no_decimals { 0 } else { currency.decimal_digits };
    let rounded = round_away_from_zero(amount, digits);
    let neg = rounded.is_sign_negative() && !rounded.is_zero();
    let body = format_grouped_number(rounded.abs(), ",", ".", digits);
    if neg {
        format!("-{}{}", currency.symbol, body)
    } else {
        format!("{}{}", currency.symbol, body)
    }
}

fn round_away_from_zero(amount: Decimal, digits: usize) -> Decimal {
    amount.round_dp_with_strategy(
        digits as u32,
        rust_decimal::RoundingStrategy::MidpointAwayFromZero,
    )
}

fn format_grouped_number(
    amount: Decimal,
    group_sep: &str,
    decimal_sep: &str,
    digits: usize,
) -> String {
    let rounded = round_away_from_zero(amount, digits);
    let neg = rounded.is_sign_negative() && !rounded.is_zero();
    let abs = rounded.abs();
    let raw = format!("{:.prec$}", abs, prec = digits);

    let (int_part, frac_part) = match raw.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (raw.as_str(), None),
    };

    let mut out = String::with_capacity(raw.len() + 8);
    if neg {
        out.push('-');
    }

    let bytes = int_part.as_bytes();
    let len = bytes.len();
    for (idx, &b) in bytes.iter().enumerate() {
        if idx > 0 && (len - idx) % 3 == 0 {
            out.push_str(group_sep);
        }
        out.push(b as char);
    }

    if let Some(frac) = frac_part {
        if digits > 0 {
            out.push_str(decimal_sep);
            out.push_str(frac);
        }
    }
    out
}

fn render_money_format(
    format: &str,
    amount: Decimal,
    currency: &MoneyCurrency,
    no_decimals: bool,
) -> String {
    let mut out = String::with_capacity(format.len() + 16);
    let mut literal_start = 0;
    let mut search = 0;

    while search < format.len() {
        let Some(rel_start) = format[search..].find("{{") else {
            break;
        };
        let start = search + rel_start;
        let Some(rel_end) = format[start + 2..].find("}}") else {
            break;
        };
        let end = start + 2 + rel_end;
        let name = format[start + 2..end].trim();

        let replacement = match name {
            "amount" => Some(format_grouped_number(
                amount,
                ",",
                ".",
                if no_decimals { 0 } else { 2 },
            )),
            "amount_no_decimals" => Some(format_grouped_number(amount, ",", ".", 0)),
            "amount_with_comma_separator" => Some(format_grouped_number(
                amount,
                ".",
                ",",
                if no_decimals { 0 } else { 2 },
            )),
            "amount_no_decimals_with_comma_separator" => {
                Some(format_grouped_number(amount, ".", ",", 0))
            }
            "amount_with_apostrophe_separator" => Some(format_grouped_number(
                amount,
                "'",
                ".",
                if no_decimals { 0 } else { 2 },
            )),
            "amount_no_decimals_with_space_separator" => {
                Some(format_grouped_number(amount, " ", ".", 0))
            }
            "amount_with_space_separator" => Some(format_grouped_number(
                amount,
                " ",
                ",",
                if no_decimals { 0 } else { 2 },
            )),
            "amount_with_period_and_space_separator" => Some(format_grouped_number(
                amount,
                " ",
                ".",
                if no_decimals { 0 } else { 2 },
            )),
            "currency" => Some(currency.code.clone()),
            "currency_symbol" => Some(currency.symbol.clone()),
            _ => None,
        };

        if let Some(val) = replacement {
            out.push_str(&format[literal_start..start]);
            out.push_str(&val);
            literal_start = end + 2;
            search = literal_start;
        } else {
            // Unknown placeholders are rendered verbatim.
            search = start + 2;
        }
    }

    if literal_start < format.len() {
        out.push_str(&format[literal_start..]);
    }
    out
}
