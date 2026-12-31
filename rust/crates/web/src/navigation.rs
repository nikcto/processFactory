//! Borrowed views over loaded documents. Sorting never changes tab or storage order.
use crate::{items, text};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProjectSort {
    #[default]
    Recent,
    Name,
    SheetsDescending,
    SheetsAscending,
}

impl From<&str> for ProjectSort {
    fn from(value: &str) -> Self {
        match value {
            "name" => Self::Name,
            "sheets-desc" => Self::SheetsDescending,
            "sheets-asc" => Self::SheetsAscending,
            _ => Self::Recent,
        }
    }
}

impl ProjectSort {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Recent => "recent",
            Self::Name => "name",
            Self::SheetsDescending => "sheets-desc",
            Self::SheetsAscending => "sheets-asc",
        }
    }
}

fn by_name<'a>(rows: &'a [Value], query: &str) -> impl Iterator<Item = (usize, &'a Value)> {
    let needle = query.trim().to_lowercase();
    rows.iter().enumerate().filter(move |(_, row)| {
        needle.is_empty() || text(row, "name").to_lowercase().contains(&needle)
    })
}

pub fn sorted_projects<'a>(
    projects: &'a [Value],
    query: &str,
    sort: ProjectSort,
) -> Vec<&'a Value> {
    let mut rows: Vec<_> = by_name(projects, query).map(|(_, row)| row).collect();
    rows.sort_by(|a, b| {
        let count = |p| items(p, "sheets").len();
        let primary = match sort {
            ProjectSort::Recent => text(b, "updatedAt").cmp(text(a, "updatedAt")),
            ProjectSort::Name => std::cmp::Ordering::Equal,
            ProjectSort::SheetsDescending => count(b).cmp(&count(a)),
            ProjectSort::SheetsAscending => count(a).cmp(&count(b)),
        };
        primary
            .then_with(|| text(a, "name").cmp(text(b, "name")))
            .then_with(|| text(a, "id").cmp(text(b, "id")))
    });
    rows
}

/// Indices refer to the original tab list, including when names are identical.
pub fn matching_sheets<'a>(sheets: &'a [Value], query: &str) -> Vec<(usize, &'a Value)> {
    by_name(sheets, query).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn numeric_count_and_deterministic_ties() {
        let projects = [
            json!({"id":"z", "name":"Цех", "sheets": [1,2]}),
            json!({"id":"x", "name":"Склад", "sheets": [1,2,3,4,5,6,7,8,9,10]}),
            json!({"id":"a", "name":"Цех", "sheets": [1,2]}),
            json!({"id":"b", "name":"Линия", "sheets": [1,2]}),
        ];
        let ids = |sort| {
            sorted_projects(&projects, "", sort)
                .into_iter()
                .map(|p| text(p, "id"))
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(ProjectSort::SheetsAscending), ["b", "a", "z", "x"]);
        assert_eq!(ids(ProjectSort::SheetsDescending), ["x", "b", "a", "z"]);
        assert_eq!(ids(ProjectSort::Name), ["b", "x", "a", "z"]);
        assert_eq!(projects[0]["id"], "z");
    }

    #[test]
    fn recent_filters_before_ordering() {
        let projects = [
            json!({"name":"А цех", "updatedAt":"2026-12-01"}),
            json!({"name":"Склад", "updatedAt":"2026-12-03"}),
            json!({"name":"Б ЦЕХ", "updatedAt":"2026-12-02"}),
        ];
        assert_eq!(
            sorted_projects(&projects, "  Цех	", ProjectSort::default()),
            [&projects[2], &projects[0]]
        );
    }

    #[test]
    fn sheet_search_preserves_original_indices_and_duplicate_names() {
        let sheets = [
            json!({"id":"1", "name":"Вход"}),
            json!({"id":"3", "name":"Приёмка рам"}),
            json!({"id":"2", "name":"Приёмка рам"}),
        ];
        assert_eq!(
            matching_sheets(&sheets, "  ЁМКА РА  "),
            [(1, &sheets[1]), (2, &sheets[2])]
        );
        assert_eq!(matching_sheets(&sheets, " 	 ").len(), 3);
        assert!(matching_sheets(&sheets, "сборка").is_empty());
    }
}
