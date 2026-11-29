//! Filtering and searching invoices — shared by the list, the CSV export and
//! anything else that needs "the invoices matching these filters".
//!
//! Keyword search goes through the FTS5 trigram index, which cannot match fewer
//! than three characters. Shorter keywords fall back to a `LIKE` scan instead,
//! as they did in the Electron build.

use crate::errors::AppResult;
use crate::models::{Invoice, InvoiceFilters};
use rusqlite::Connection;

/// Shortest keyword the trigram index can match.
const FTS_MIN_KEYWORD_CHARS: usize = 3;

/// How the keyword of a filter is matched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeywordMatch {
    /// `invoices_fts MATCH ?` with this phrase.
    FullText(String),
    /// Every word is matched with `LIKE '%…%'` over the searchable columns; all
    /// words have to occur.
    Like(Vec<String>),
}

/// Decide how a keyword is matched.
///
/// The keyword is trimmed. For the index, each whitespace-separated word is
/// quoted so that FTS5 takes it literally instead of as query syntax.
pub fn keyword_match(keyword: &str) -> KeywordMatch {
    let words: Vec<&str> = keyword.split_whitespace().collect();
    if words.iter().all(|word| word.chars().count() >= FTS_MIN_KEYWORD_CHARS) {
        let phrase = words
            .iter()
            .map(|word| format!("\"{}\"", word.replace('"', "\"\"")))
            .collect::<Vec<_>>()
            .join(" ");
        KeywordMatch::FullText(phrase)
    } else {
        KeywordMatch::Like(words.iter().map(|word| word.to_string()).collect())
    }
}

const LIKE_COLUMNS: &str =
    "(i.invoice_number LIKE ? OR i.seller_name LIKE ? OR i.buyer_name LIKE ? \
     OR i.invoice_type LIKE ? OR i.invoice_content LIKE ? OR i.file_name LIKE ?)";

/// `(…) AND (…)` — one LIKE scan per word.
fn like_condition(words: &[String]) -> String {
    vec![LIKE_COLUMNS; words.len()].join(" AND ")
}

/// A prepared filter: the SQL fragments plus the parameters they bind, in order.
pub struct InvoiceQuery {
    /// The keyword is matched through `invoices_fts`; join it on `id = rowid`.
    pub joins_fts: bool,
    /// SQL placed after `FROM invoices i`; empty or starts with `WHERE`.
    pub where_sql: String,
    pub params: Vec<Box<dyn rusqlite::types::ToSql>>,
}

/// Compile the filters to SQL. Every condition is optional; an absent filter
/// adds nothing.
pub fn build_query(filters: &InvoiceFilters) -> InvoiceQuery {
    let mut conditions: Vec<String> = Vec::new();
    let mut params: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();

    // Text filters: `column = ?` / `column LIKE ?` with the given value.
    let mut text_filter = |condition: &'static str, value: &Option<String>, like: bool| {
        if let Some(value) = non_empty(value) {
            conditions.push(condition.to_string());
            params.push(Box::new(if like { format!("%{value}%") } else { value }));
        }
    };
    text_filter("i.status = ?", &filters.status, false);
    text_filter("i.invoice_date >= ?", &filters.date_from, false);
    text_filter("i.invoice_date <= ?", &filters.date_to, false);
    text_filter("i.source = ?", &filters.source, false);
    text_filter("i.category = ?", &filters.category, false);
    text_filter("i.buyer_name LIKE ?", &filters.buyer_name, true);

    // The amount range refers to the total incl. tax, as the list shows it.
    if let Some(amount_from) = filters.amount_from {
        conditions.push("i.total_amount >= ?".to_string());
        params.push(Box::new(amount_from));
    }
    if let Some(amount_to) = filters.amount_to {
        conditions.push("i.total_amount <= ?".to_string());
        params.push(Box::new(amount_to));
    }

    // The keyword leads the WHERE clause when present, so its condition and
    // parameters go in front of the others.
    let mut joins_fts = false;
    if let Some(keyword) = non_empty(&filters.keyword) {
        let (condition, keyword_params): (String, Vec<Box<dyn rusqlite::types::ToSql>>) =
            match keyword_match(&keyword) {
                KeywordMatch::FullText(phrase) => {
                    joins_fts = true;
                    (FTS_MATCH.to_string(), vec![Box::new(phrase)])
                }
                KeywordMatch::Like(words) => {
                    let patterns = words
                        .iter()
                        .flat_map(|word| {
                            (0..6).map(move |_| {
                                Box::new(format!("%{word}%")) as Box<dyn rusqlite::types::ToSql>
                            })
                        })
                        .collect();
                    (like_condition(&words), patterns)
                }
            };
        conditions.insert(0, condition);
        params.splice(0..0, keyword_params);
    }

    let where_sql = if conditions.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conditions.join(" AND "))
    };

    InvoiceQuery {
        joins_fts,
        where_sql,
        params,
    }
}

fn non_empty(value: &Option<String>) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// The FTS5 table is not aliased: `MATCH` wants the table name on its left.
const FROM_WITH_FTS: &str = "FROM invoices i JOIN invoices_fts ON i.id = invoices_fts.rowid";
const FTS_MATCH: &str = "invoices_fts MATCH ?";

fn from_sql(query: &InvoiceQuery) -> &'static str {
    if query.joins_fts {
        FROM_WITH_FTS
    } else {
        "FROM invoices i"
    }
}

fn references(query: &InvoiceQuery) -> Vec<&dyn rusqlite::types::ToSql> {
    query.params.iter().map(|param| param.as_ref()).collect()
}

/// Number of invoices matching the filters.
pub fn count_invoices(conn: &Connection, query: &InvoiceQuery) -> AppResult<i64> {
    let sql = format!("SELECT COUNT(*) {} {}", from_sql(query), query.where_sql);
    let params = references(query);
    let count = conn.query_row(&sql, params.as_slice(), |row| row.get(0))?;
    Ok(count)
}

/// The invoices matching the filters, newest first.
///
/// `limit` is `(page size, offset)`; `None` loads everything.
pub fn load_invoices(
    conn: &Connection,
    query: &InvoiceQuery,
    limit: Option<(i64, i64)>,
) -> AppResult<Vec<Invoice>> {
    // The columns are qualified: with the full-text table joined, its columns
    // (it mirrors the invoice columns) would make bare names ambiguous.
    let columns: String = crate::commands::invoices::SELECT_COLUMNS
        .split(',')
        .map(|column| format!("i.{}", column.trim()))
        .collect::<Vec<_>>()
        .join(", ");
    let mut sql = format!(
        // Ties on the timestamp (second resolution) fall back to the newest row first.
        "SELECT {columns} {} {} ORDER BY i.created_at DESC, i.id DESC",
        from_sql(query),
        query.where_sql
    );
    let mut params = references(query);
    let (page_size, offset) = limit.unwrap_or((-1, 0));
    if limit.is_some() {
        sql.push_str(" LIMIT ? OFFSET ?");
        params.push(&page_size);
        params.push(&offset);
    }

    let mut stmt = conn.prepare(&sql)?;
    let invoices = stmt
        .query_map(params.as_slice(), crate::commands::invoices::invoice_from_row)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(invoices)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filter(json: serde_json::Value) -> InvoiceFilters {
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn short_keywords_use_like_and_long_ones_the_index() {
        assert_eq!(keyword_match("滴滴"), KeywordMatch::Like(vec!["滴滴".into()]));
        assert_eq!(keyword_match("  A "), KeywordMatch::Like(vec!["A".into()]));
        // One short word is enough to leave the index, which cannot match it.
        assert_eq!(
            keyword_match("餐饮 发票"),
            KeywordMatch::Like(vec!["餐饮".into(), "发票".into()])
        );
        assert_eq!(
            keyword_match(" 上海科技 增值税 "),
            KeywordMatch::FullText("\"上海科技\" \"增值税\"".into())
        );
        // One word too short sends the whole keyword to the LIKE scan.
        assert_eq!(
            keyword_match("上海科技 发票"),
            KeywordMatch::Like(vec!["上海科技".into(), "发票".into()])
        );
        // Words are quoted separately; embedded quotes are doubled.
        assert_eq!(
            keyword_match("上海科技 \"增值\"税"),
            KeywordMatch::FullText("\"上海科技\" \"\"\"增值\"\"税\"".into())
        );
    }

    /// The value a bound parameter will have.
    fn value(param: &dyn rusqlite::types::ToSql) -> rusqlite::types::Value {
        use rusqlite::types::ToSqlOutput;
        match param.to_sql().unwrap() {
            ToSqlOutput::Owned(value) => value,
            ToSqlOutput::Borrowed(value) => rusqlite::types::Value::from(value),
            other => panic!("unexpected SQL value: {other:?}"),
        }
    }

    #[test]
    fn filters_compile_to_sql_with_parameters_in_order() {
        let query = build_query(&filter(serde_json::json!({
            "status": "unreimbursed",
            "keyword": "上海科技",
            "amountFrom": 100,
            "amountTo": 300,
            "category": "差旅"
        })));

        assert!(query.joins_fts);
        // The keyword condition leads the WHERE clause, so its parameter comes first.
        assert_eq!(
            query.where_sql,
            "WHERE invoices_fts MATCH ? AND i.status = ? AND i.category = ? AND i.total_amount >= ? AND i.total_amount <= ?"
        );
        let values: Vec<rusqlite::types::Value> =
            query.params.iter().map(|param| value(param.as_ref())).collect();
        assert_eq!(
            values,
            vec![
                rusqlite::types::Value::Text("\"上海科技\"".into()),
                rusqlite::types::Value::Text("unreimbursed".into()),
                rusqlite::types::Value::Text("差旅".into()),
                rusqlite::types::Value::Real(100.0),
                rusqlite::types::Value::Real(300.0),
            ]
        );
    }

    #[test]
    fn a_short_keyword_scans_the_searchable_columns() {
        let query = build_query(&filter(serde_json::json!({ "keyword": "滴滴" })));
        assert!(!query.joins_fts);
        assert!(query.where_sql.starts_with("WHERE (i.invoice_number LIKE ? OR i.seller_name LIKE ?"));
        assert_eq!(query.params.len(), 6);
        assert_eq!(
            value(query.params[0].as_ref()),
            rusqlite::types::Value::Text("%滴滴%".into())
        );
    }

    #[test]
    fn blank_filters_are_ignored() {
        let query = build_query(&filter(serde_json::json!({ "status": "", "keyword": "   " })));
        assert!(!query.joins_fts);
        assert!(query.where_sql.is_empty());
        assert!(query.params.is_empty());
    }

    #[test]
    fn queries_run_against_a_database() {
        let dir = std::env::temp_dir().join(format!("ih-invoice-query-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let conn = crate::services::db::initialize_file(&dir.join("test.db")).unwrap();
        for (id, number, seller, total) in [
            (1, "26030000000000000001", "滴滴出行科技有限公司", 88.5),
            (2, "26030000000000000002", "上海某某餐饮管理有限公司", 1200.0),
            (3, "26030000000000000003", "中国石化销售股份有限公司", 300.0),
        ] {
            conn.execute(
                "INSERT INTO invoices (id, invoice_number, seller_name, amount, total_amount, file_path, file_type, source, status)
                 VALUES (?1, ?2, ?3, ?4, ?4, '/x', 'pdf', 'manual', 'unreimbursed')",
                rusqlite::params![id, number, seller, total],
            )
            .unwrap();
        }

        let rows = |filters: serde_json::Value| {
            let query = build_query(&filter(filters));
            let invoices = load_invoices(&conn, &query, None).unwrap();
            assert_eq!(count_invoices(&conn, &query).unwrap(), invoices.len() as i64);
            invoices
        };
        let ids = |invoices: &[Invoice]| -> Vec<i64> { invoices.iter().map(|i| i.id).collect() };

        // Newest first when unfiltered.
        assert_eq!(ids(&rows(serde_json::json!({}))), vec![3, 2, 1]);
        // Two characters: cannot go through the trigram index, matched by LIKE.
        assert_eq!(ids(&rows(serde_json::json!({ "keyword": "滴滴" }))), vec![1]);
        assert_eq!(ids(&rows(serde_json::json!({ "keyword": "石化" }))), vec![3]);
        // Three or more: through the index.
        assert_eq!(ids(&rows(serde_json::json!({ "keyword": "餐饮管理" }))), vec![2]);
        assert_eq!(ids(&rows(serde_json::json!({ "keyword": "0000000002" }))), vec![2]);
        assert_eq!(ids(&rows(serde_json::json!({ "keyword": "不存在的词" }))), Vec::<i64>::new());
        assert_eq!(ids(&rows(serde_json::json!({ "keyword": "上海 管理" }))), vec![2]);
        // Several short words: every one of them has to occur.
        assert_eq!(ids(&rows(serde_json::json!({ "keyword": "上海 餐饮" }))), vec![2]);
        assert_eq!(ids(&rows(serde_json::json!({ "keyword": "上海 石化" }))), Vec::<i64>::new());
        // The amount range looks at the total incl. tax.
        assert_eq!(ids(&rows(serde_json::json!({ "amountFrom": 100 }))), vec![3, 2]);
        assert_eq!(ids(&rows(serde_json::json!({ "amountFrom": 100, "amountTo": 500 }))), vec![3]);
        // Filters combine, and the keyword parameter keeps its place.
        assert_eq!(
            ids(&rows(serde_json::json!({ "keyword": "有限", "amountFrom": 1000 }))),
            vec![2]
        );
        // Paging.
        let query = build_query(&filter(serde_json::json!({})));
        assert_eq!(ids(&load_invoices(&conn, &query, Some((2, 0))).unwrap()), vec![3, 2]);
        assert_eq!(ids(&load_invoices(&conn, &query, Some((2, 2))).unwrap()), vec![1]);

        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
