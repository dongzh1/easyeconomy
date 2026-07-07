//! 金额格式化与解析（纯函数，无外部依赖，重点单测对象）。
//!
//! 金额一律 `i64`、无小数；展示时用 [`format_cn`] 压成「万/亿/万亿/亿亿」，
//! 管理员输入时用 [`parse_cn`] 反解析「5万 / 3.5亿 / 1000000」。
//! 解析全程走定点整数算法，**绝不用 `f64` 乘**（浮点会让 `3.5万` 变成 35000.0000001）。

/// 万 = 1e4。
pub const WAN: u64 = 10_000;
/// 亿 = 1e8。
pub const YI: u64 = 100_000_000;
/// 万亿 = 1e12。
pub const WANYI: u64 = 1_000_000_000_000;
/// 亿亿 = 1e16（i64 上限 9.22e18 落在此档内）。
pub const YIYI: u64 = 10_000_000_000_000_000;

/// 用默认 2 位小数精度格式化金额（等价 `format_cn_opts(amount, 2)`）。
#[must_use]
pub fn format_cn(amount: i64) -> String {
    format_cn_opts(amount, 2)
}

/// 把金额格式化为中文单位串。
///
/// `max_decimals` 是大额显示的近似小数上界（0 = 纯整数）。规则：
/// 整除单位则输出纯整数（`1万` 而非 `1.0万`）；否则补最多 `max_decimals` 位并去掉尾零。
/// 精确值永远以底层 `i64` 为准，本函数只服务展示。
#[must_use]
pub fn format_cn_opts(amount: i64, max_decimals: u8) -> String {
    let neg = amount < 0;
    // unsigned_abs 天然安全处理 i64::MIN（其绝对值超出 i64 正区间）。
    let v = amount.unsigned_abs();
    let sign = if neg { "-" } else { "" };

    let (unit, name): (u64, &str) = if v >= YIYI {
        (YIYI, "亿亿")
    } else if v >= WANYI {
        (WANYI, "万亿")
    } else if v >= YI {
        (YI, "亿")
    } else if v >= WAN {
        (WAN, "万")
    } else {
        return format!("{sign}{v}");
    };

    let int = v / unit;
    let rem = v % unit;
    if rem == 0 || max_decimals == 0 {
        return format!("{sign}{int}{name}");
    }

    // rem < unit <= 1e16, scale <= 100 → rem*scale <= 1e18 < u64::MAX，不溢出。
    let scale = 10u64.pow(u32::from(max_decimals));
    let frac = rem * scale / unit;
    let width = max_decimals as usize;
    let mut fs = format!("{frac:0width$}");
    while fs.ends_with('0') {
        fs.pop();
    }
    if fs.is_empty() {
        format!("{sign}{int}{name}")
    } else {
        format!("{sign}{int}.{fs}{name}")
    }
}

/// [`parse_cn`] 的失败原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseMoneyError {
    /// 空输入。
    Empty,
    /// 数字部分无法解析。
    BadNumber,
    /// 结果不是整数（无小数场景，如 `1.23456万`）。
    NonInteger,
    /// 数值溢出 `i64`。
    Overflow,
    /// 出现多个小数点。
    TooManyDots,
}

impl std::fmt::Display for ParseMoneyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let msg = match self {
            Self::Empty => "金额不能为空",
            Self::BadNumber => "无法识别的数字",
            Self::NonInteger => "金额必须为整数（3.5万可以，1.23456万 不行）",
            Self::Overflow => "金额超出上限",
            Self::TooManyDots => "小数点过多",
        };
        f.write_str(msg)
    }
}

/// 剥离中文单位后缀，返回 `(数字部分, 单位倍率)`。longest-match：万亿 > 亿 > 万。
fn split_unit(s: &str) -> (&str, u64) {
    for (suffix, unit) in [("亿亿", YIYI), ("万亿", WANYI), ("亿", YI), ("万", WAN)] {
        if let Some(prefix) = s.strip_suffix(suffix) {
            return (prefix, unit);
        }
    }
    (s, 1)
}

/// 把「5万 / 3.5亿 / 1000000」解析成整数金额。
///
/// 走定点整数算法：小数尾数按 `10^frac_len` 放大成整数再乘单位，
/// 最后要求能被 `10^frac_len` 整除，否则判 [`ParseMoneyError::NonInteger`] 拒绝。
///
/// # Errors
/// 见 [`ParseMoneyError`]：空、非数字、非整数、溢出、多小数点。
pub fn parse_cn(input: &str) -> Result<i64, ParseMoneyError> {
    let s = input.trim();
    if s.is_empty() {
        return Err(ParseMoneyError::Empty);
    }
    let neg = s.starts_with('-');
    let s = s.trim_start_matches(['-', '+']);

    let (num, unit) = split_unit(s);
    let num = num.trim();

    let (ip, fp) = match num.split_once('.') {
        Some((_, frac)) if frac.contains('.') => return Err(ParseMoneyError::TooManyDots),
        Some((int, frac)) => (int, frac),
        None => (num, ""),
    };
    let ip = if ip.is_empty() { "0" } else { ip };
    let frac_len = fp.len() as u32;

    let iv: u64 = ip.parse().map_err(|_| ParseMoneyError::BadNumber)?;
    let fv: u64 = if fp.is_empty() {
        0
    } else {
        fp.parse().map_err(|_| ParseMoneyError::BadNumber)?
    };

    let pow = 10u64.checked_pow(frac_len).ok_or(ParseMoneyError::Overflow)?;
    let scaled = iv
        .checked_mul(pow)
        .and_then(|x| x.checked_add(fv))
        .ok_or(ParseMoneyError::Overflow)?;
    let total = scaled.checked_mul(unit).ok_or(ParseMoneyError::Overflow)?;
    if total % pow != 0 {
        return Err(ParseMoneyError::NonInteger);
    }

    let amount = i128::from(total / pow);
    let amount = if neg { -amount } else { amount };
    i64::try_from(amount).map_err(|_| ParseMoneyError::Overflow)
}

#[cfg(test)]
mod tests {
    use super::{ParseMoneyError, format_cn, parse_cn};

    #[test]
    fn format_thresholds() {
        assert_eq!(format_cn(0), "0");
        assert_eq!(format_cn(999), "999");
        assert_eq!(format_cn(9999), "9999");
        assert_eq!(format_cn(10_000), "1万");
        assert_eq!(format_cn(15_000), "1.5万");
        assert_eq!(format_cn(12_300), "1.23万");
        assert_eq!(format_cn(100_000_000), "1亿");
        assert_eq!(format_cn(350_000_000), "3.5亿");
        assert_eq!(format_cn(1_000_000_000_000), "1万亿");
    }

    #[test]
    fn format_negative_and_min() {
        assert_eq!(format_cn(-10_000), "-1万");
        // i64::MIN 的绝对值超出 i64，靠 unsigned_abs 处理，不 panic。
        let s = format_cn(i64::MIN);
        assert!(s.starts_with('-'));
    }

    #[test]
    fn parse_units() {
        assert_eq!(parse_cn("1000000"), Ok(1_000_000));
        assert_eq!(parse_cn("5万"), Ok(50_000));
        assert_eq!(parse_cn("3.5亿"), Ok(350_000_000));
        assert_eq!(parse_cn("1.234万"), Ok(12_340));
        assert_eq!(parse_cn(" 2万亿 "), Ok(2_000_000_000_000));
        assert_eq!(parse_cn("-3万"), Ok(-30_000));
    }

    #[test]
    fn parse_rejects_non_integer() {
        assert_eq!(parse_cn("1.23456万"), Err(ParseMoneyError::NonInteger));
        assert_eq!(parse_cn(""), Err(ParseMoneyError::Empty));
        assert_eq!(parse_cn("abc"), Err(ParseMoneyError::BadNumber));
    }

    #[test]
    fn round_trip_sample() {
        for v in [0i64, 1, 9999, 10_000, 350_000_000, 1_000_000_000_000] {
            let s = format_cn(v);
            if let Ok(back) = parse_cn(&s) {
                assert_eq!(back, v, "round trip failed for {v} -> {s}");
            }
        }
    }
}
