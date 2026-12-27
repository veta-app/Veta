//! What a formula may have meant by a function name that isn't one: the
//! name spreadsheets, SQL or pandas give one of ours, or a near miss.

use super::functions::functions;

/// Names used elsewhere (without `_` or `.`), and ours. Those that differ
/// only by an underscore (`ISNULL`, `ROUNDUP`) or a letter are found
/// without being here.
const ELSEWHERE: &[(&str, &str)] = &[
    ("average", "mean"),
    ("avg", "mean"),
    ("ceiling", "ceil"),
    ("char", "cast"),
    ("coalesce", "fill_null"),
    ("combin", "combinations"),
    ("concatenate", "concat"),
    ("convert", "cast"),
    ("correl", "corr"),
    ("counta", "count"),
    ("countdistinct", "n_unique"),
    ("covar", "cov"),
    ("cumsum", "cum_sum"),
    ("datevalue", "to_date"),
    ("eomonth", "end_of"),
    ("fact", "factorial"),
    ("fillna", "fill_null"),
    ("ifblank", "fill_null"),
    ("iferror", "fill_null"),
    ("ifna", "fill_null"),
    ("ifnull", "fill_null"),
    ("iif", "if"),
    ("instr", "find"),
    ("int", "floor"),
    ("isblank", "is_null"),
    ("isempty", "is_null"),
    ("isna", "is_null"),
    ("lcase", "lower"),
    ("length", "len"),
    ("ltrim", "trim_start"),
    ("lpad", "pad_start"),
    ("mid", "slice"),
    ("nunique", "n_unique"),
    ("nvl", "fill_null"),
    ("percentile", "quantile"),
    ("permut", "permutations"),
    ("position", "find"),
    ("proper", "title"),
    ("regexextract", "extract"),
    ("regexmatch", "matches"),
    ("regexpreplace", "replace_pattern"),
    ("regexreplace", "replace_pattern"),
    ("rept", "repeat"),
    ("rownumber", "row"),
    ("rpad", "pad_end"),
    ("rtrim", "trim_end"),
    ("search", "find"),
    ("standardize", "zscore"),
    ("stddev", "std"),
    ("stdev", "std"),
    ("stdevp", "std"),
    ("stdevs", "std"),
    ("strip", "trim"),
    ("strlen", "len"),
    ("substitute", "replace"),
    ("substr", "slice"),
    ("substring", "slice"),
    ("switch", "ifs"),
    ("text", "format"),
    ("textjoin", "concat_with"),
    ("textsplit", "split"),
    ("ucase", "upper"),
    ("value", "cast"),
    ("variance", "var"),
    ("varp", "var"),
    ("vars", "var"),
    ("weeknum", "week"),
];

/// The function `name` may have meant.
pub(super) fn suggestion(name: &str) -> Option<&'static str> {
    // Without a module in front (`text.length`), unless what is in front
    // is part of the name (`STDEV.S`).
    let last = name.rsplit_once('.').map(|(_, last)| plain(last));
    let whole = plain(name);
    let same = |ours: &str, theirs: &str| ours == whole || last.as_deref() == Some(theirs);
    if let Some((_, ours)) = ELSEWHERE.iter().find(|(theirs, _)| same(theirs, theirs)) {
        return Some(ours);
    }
    let written = last.filter(|l| l.len() > 1).unwrap_or(whole);
    functions()
        .map(|(_, ours, _)| (distance(&written, &plain(ours)), ours))
        // One letter in three may be wrong.
        .filter(|(distance, _)| *distance <= written.chars().count() / 3)
        // Of equally near ones, one that starts the same.
        .min_by_key(|(distance, ours)| (*distance, ours.chars().next() != written.chars().next()))
        .map(|(_, ours)| ours)
}

/// `name` in lower case, without `_` and `.`.
fn plain(name: &str) -> String {
    name.chars()
        .filter(|c| !matches!(c, '_' | '.'))
        .flat_map(char::to_lowercase)
        .collect()
}

/// Letters to add, remove or change to turn `a` into `b` (Levenshtein).
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    // The distances from what is read of `a` to each start of `b`.
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut before = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let changed = before + usize::from(x != *y);
            before = row[j + 1];
            row[j + 1] = changed.min(before + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_elsewhere_and_near_misses() {
        for (written, ours) in [
            ("ISNULL", Some("is_null")),
            ("IsBlank", Some("is_null")),
            ("STDEV.S", Some("std")),
            ("text.length", Some("len")),
            ("CONCATENATE", Some("concat")),
            ("ROUNDUP", Some("round_up")),
            ("rolling_maen", Some("rolling_mean")),
            ("uper", Some("upper")),
            ("sqr", Some("sqrt")),
            ("frob", None),
            ("vlookup", None),
            ("x", None),
            ("é", None),
            ("_", None),
            (".", None),
        ] {
            assert_eq!(suggestion(written), ours, "{written}");
        }
    }

    #[test]
    fn suggested_names_are_functions() {
        for (theirs, ours) in ELSEWHERE {
            assert!(functions().any(|(_, name, _)| name == *ours), "{ours}");
            assert!(super::super::functions::find(theirs).is_none(), "{theirs}");
            assert_eq!(plain(theirs), *theirs);
        }
    }
}
