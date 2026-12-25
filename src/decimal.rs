//! Exact fixed-point decimals. The product of two 18-digit coefficients fits i128.
use crate::actions::Failure;

const SCALE: i128 = 1_000_000;
const LIMIT: i128 = 1_000_000_000_000_000_000;
const INVALID: Failure = Failure(422, "invalid_decimal");
const RANGE: Failure = Failure(422, "decimal_overflow");
const INEXACT: Failure = Failure(422, "decimal_inexact");

#[derive(PartialEq, Eq, PartialOrd, Ord, Debug, Clone, Copy)]
pub(crate) struct Decimal(i128);

impl Decimal {
    pub fn parse(text: &str) -> Result<Self, Failure> {
        let number = text.strip_prefix('-').unwrap_or(text);
        let (whole, frac) = match number.split_once('.') {
            Some((_, "")) => return Err(INVALID),
            Some(parts) => parts,
            None => (number, ""),
        };
        if whole.is_empty()
            || whole.len() > 12
            || frac.len() > 6
            || !whole
                .bytes()
                .chain(frac.bytes())
                .all(|b| b.is_ascii_digit())
        {
            return Err(INVALID);
        }
        let units = whole.parse::<i128>().map_err(|_| INVALID)? * SCALE;
        let part = frac
            .bytes()
            .fold(0i128, |v, d| v * 10 + i128::from(d - b'0'));
        let raw = units + part * 10i128.pow(6 - frac.len() as u32);
        Ok(Self(if text.starts_with('-') { -raw } else { raw }))
    }

    fn bounded(raw: i128) -> Result<Self, Failure> {
        if raw.abs() >= LIMIT {
            Err(RANGE)
        } else {
            Ok(Self(raw))
        }
    }

    fn exact(n: i128, d: i128) -> Result<Self, Failure> {
        if d == 0 {
            return Err(Failure(422, "division_by_zero"));
        }
        let result = Self::bounded(n / d)?;
        if n % d != 0 {
            return Err(INEXACT);
        }
        Ok(result)
    }

    pub fn add(self, rhs: Self) -> Result<Self, Failure> {
        Self::bounded(self.0 + rhs.0)
    }
    pub fn sub(self, rhs: Self) -> Result<Self, Failure> {
        Self::bounded(self.0 - rhs.0)
    }
    pub fn mul(self, rhs: Self) -> Result<Self, Failure> {
        Self::exact(self.0 * rhs.0, SCALE)
    }
    pub fn div(self, rhs: Self) -> Result<Self, Failure> {
        Self::exact(self.0 * SCALE, rhs.0)
    }
    pub fn round(self, places: u64) -> Result<Self, Failure> {
        if places > 6 {
            return Err(INVALID);
        }
        let step = 10i128.pow(6 - places as u32);
        let q = self.0 / step;
        let twice = 2 * (self.0 % step).abs();
        let bump = twice > step || (twice == step && q % 2 != 0);
        Self::bounded((q + if bump { self.0.signum() } else { 0 }) * step)
    }

    pub fn text(self) -> String {
        let n = self.0.abs();
        let sign = if self.0 < 0 { "-" } else { "" };
        format!("{sign}{}.{:06}", n / SCALE, n % SCALE)
            .trim_end_matches('0')
            .trim_end_matches('.')
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn d(s: &str) -> Decimal {
        Decimal::parse(s).unwrap()
    }
    #[test]
    fn exact_and_checked() {
        assert_eq!(d("0.1").add(d("0.2")).unwrap().text(), "0.3");
        assert_eq!(d("-0.000000").text(), "0");
        assert_eq!(d("3.5").sub(d("5")).unwrap().text(), "-1.5");
        assert_eq!(d("0.000001").mul(d("1.0")).unwrap().text(), "0.000001");
        assert_eq!(d("0.000001").mul(d("0.1")), Err(INEXACT));
        assert_eq!(d("1").div(d("3")), Err(INEXACT));
        assert_eq!(d("1").div(d("0")), Err(Failure(422, "division_by_zero")));
        assert_eq!(d("1").div(d("8")).unwrap().text(), "0.125");
        let max = d("999999999999.999999");
        assert_eq!(max.mul(max), Err(RANGE));
        assert_eq!(max.add(d("0.000001")), Err(RANGE));
        assert_eq!(max.round(5), Err(RANGE));
        for bad in [
            "",
            "-",
            "1.",
            "1e2",
            ".3",
            "0.0000001",
            "1000000000000",
            "+5",
            " 1",
        ] {
            assert_eq!(Decimal::parse(bad), Err(INVALID));
        }
        for (src, want) in [
            ("2.345", "2.34"),
            ("2.355", "2.36"),
            ("-2.345", "-2.34"),
            ("-2.355", "-2.36"),
        ] {
            assert_eq!(d(src).round(2).unwrap().text(), want);
        }
    }
}
