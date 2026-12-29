use std::collections::BTreeSet;

use app_core::feed::WeeklyIssue;
use chrono::Datelike;

pub fn issue_label(number: u32) -> String {
    format!("第 {number} 期")
}

pub fn compact_heading(issue: Option<&WeeklyIssue>) -> (String, Option<String>) {
    let Some(issue) = issue else {
        return ("每周必看 · 最新一期".into(), None);
    };
    let caption = format!("第{}期", issue.number);
    match issue.subject.trim() {
        "" => (caption, None),
        subject => (subject.to_owned(), Some(caption)),
    }
}

pub fn issue_year(issue: &WeeklyIssue) -> Option<i32> {
    issue.dates.map(|dates| dates.start.year()).or_else(|| {
        let (year, _) = issue.name.split_once('第')?;
        if year.len() != 4 || !year.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        year.parse::<i32>().ok().filter(|year| *year > 0)
    })
}

pub fn year_options(issues: &[WeeklyIssue]) -> impl Iterator<Item = Option<i32>> {
    let years: BTreeSet<_> = issues.iter().filter_map(issue_year).collect();
    std::iter::once(None).chain(years.into_iter().rev().map(Some))
}

pub fn issue_matches(issue: &WeeklyIssue, year: Option<i32>, query: &str) -> bool {
    if year.is_some() && year != issue_year(issue) {
        return false;
    }
    if query.is_empty() {
        return true;
    }
    let query = query.to_lowercase();
    issue.subject.to_lowercase().contains(&query)
        || issue.name.to_lowercase().contains(&query)
        || issue_label(issue.number).contains(&query)
        || issue_year(issue).is_some_and(|year| year.to_string().contains(&query))
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::feed::WeeklyIssueDates;
    use chrono::NaiveDate;

    fn issue(number: u32, name: &str) -> WeeklyIssue {
        WeeklyIssue {
            number,
            name: name.into(),
            subject: "黎曼 Riemann".into(),
            dates: None,
        }
    }

    #[test]
    fn compact_heading_prefers_the_subject_and_falls_back_to_the_issue_number() {
        let mut weekly = issue(35, "2019第35期");
        assert_eq!(
            compact_heading(Some(&weekly)),
            (weekly.subject.clone(), Some("第35期".into()))
        );
        weekly.subject = "  ".into();
        assert_eq!(compact_heading(Some(&weekly)), ("第35期".into(), None));
        assert_eq!(compact_heading(None), ("每周必看 · 最新一期".into(), None));
    }

    #[test]
    fn cross_year_issue_starts_in_the_selected_year() {
        let mut issue = issue(402, "2027第402期");
        issue.dates = Some(WeeklyIssueDates {
            start: NaiveDate::from_ymd_opt(2026, 12, 31).unwrap(),
            end: NaiveDate::from_ymd_opt(2027, 1, 6).unwrap(),
        });
        assert_eq!(issue_year(&issue), Some(2026));
        for query in ["黎曼", "RIEMANN", "402", "第 402 期", "2026", "2027第402期"] {
            assert!(issue_matches(&issue, None, query), "{query}");
        }
        assert!(!issue_matches(&issue, None, "2025"));
    }

    #[test]
    fn year_and_query_narrow_the_original_order_without_losing_undated_issues() {
        let issues = [
            issue(402, "2026第402期"),
            issue(390, "2026第390期"),
            issue(354, "2025第354期"),
            issue(1, "特别篇"),
        ];
        assert_eq!(year_options(&issues).collect::<Vec<_>>(), [None, Some(2026), Some(2025)]);
        let matches = |year, query| {
            issues
                .iter()
                .filter(|issue| issue_matches(issue, year, query))
                .map(|issue| issue.number)
                .collect::<Vec<_>>()
        };
        assert_eq!(matches(None, ""), [402, 390, 354, 1]);
        assert_eq!(matches(Some(2026), "黎曼"), [402, 390]);
        assert!(matches(Some(2025), "402").is_empty());
        assert_eq!(matches(None, "特别篇"), [1]);
        assert!(matches(Some(2026), "特别篇").is_empty());
        for name in ["0000第1期", "025第1期", "特别篇", "+123第1期"] {
            assert_eq!(issue_year(&issue(1, name)), None);
        }
    }
}
