//! Reconcile an authenticated project/3 publication prefix with independent file observations.
use serde_json::{json, Value};

pub(super) fn reconcile(records: &[Value], rows: &mut [Value]) -> Result<&'static str, String> {
    for row in rows.iter_mut() {
        row["publication_attempted"] = json!(false);
        row["publication_confirmed"] = json!(false);
    }
    let mut cursor = 0;
    let mut pending = false;
    for event in records.iter().skip(2) {
        let row = rows.get_mut(cursor).ok_or("unexpected journal tail")?;
        let expected = if pending { "published" } else { "publishing" };
        if event["phase"] != expected || event["data"]["dbno"] != row["dbno"] {
            return Err("journal conflicts with on-disk database".into());
        }
        if pending {
            if row["state"] != "published" {
                return Err("confirmed publication conflicts with disk".into());
            }
            row["publication_confirmed"] = json!(true);
            cursor += 1;
        } else {
            row["publication_attempted"] = json!(true);
        }
        pending = !pending;
    }
    let mut published = 0;
    for (i, row) in rows.iter().enumerate() {
        match row["state"].as_str() {
            Some("published") if i == published && row["publication_attempted"] == true => {
                published += 1
            }
            Some("not_published") => (),
            _ => return Ok("indeterminate"),
        }
    }
    Ok(if published == 0 {
        "not_committed"
    } else if published < rows.len() {
        "partial"
    } else if cursor == rows.len() {
        "verified"
    } else {
        "indeterminate"
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn event(phase: &str, n: u32) -> Value {
        json!({"phase":phase,"data":{"dbno":n}})
    }
    #[test]
    fn only_a_complete_durable_prefix_confirms_visible_files() {
        let events = [
            json!({}),
            json!({}),
            event("publishing", 8000),
            event("published", 8000),
            event("publishing", 7997),
            event("published", 7997),
        ];
        for (n, status) in [
            (2, "indeterminate"),
            (3, "indeterminate"),
            (4, "indeterminate"),
            (5, "indeterminate"),
            (6, "verified"),
        ] {
            let mut rows = [
                json!({"dbno":8000,"state":"published"}),
                json!({"dbno":7997,"state":"published"}),
            ];
            assert_eq!(reconcile(&events[..n], &mut rows).unwrap(), status);
            assert_eq!(rows[0]["publication_attempted"], n >= 3);
            assert_eq!(rows[0]["publication_confirmed"], n >= 4);
            assert_eq!(rows[1]["publication_attempted"], n >= 5);
            assert_eq!(rows[1]["publication_confirmed"], n >= 6);
        }
    }

    #[test]
    fn unattempted_and_uncertain_peers_are_distinct() {
        let mut rows = [
            json!({"dbno":8000,"state":"published"}),
            json!({"dbno":7997,"state":"not_published"}),
        ];
        let mut log = vec![json!({}), json!({}), event("publishing", 8000)];
        assert_eq!(reconcile(&log, &mut rows).unwrap(), "partial");
        assert_eq!(rows[1]["publication_attempted"], false);
        log.extend([event("published", 8000), event("publishing", 7997)]);
        assert_eq!(reconcile(&log, &mut rows).unwrap(), "partial");
        assert_eq!(rows[1]["publication_attempted"], true);
        rows[1]["state"] = json!("indeterminate");
        assert_eq!(reconcile(&log, &mut rows).unwrap(), "indeterminate");
        log.push(event("published", 7997));
        assert!(reconcile(&log, &mut rows).is_err());
        log.pop();
        log.push(event("publishing", 7997));
        assert!(reconcile(&log, &mut rows).is_err());
    }

    #[test]
    fn primary_and_three_peers_require_each_publication_confirmation() {
        let order = [8000, 5100, 7997, 7999];
        let mut log = vec![json!({}), json!({})];
        let mut rows = order.map(|n| json!({"dbno":n,"state":"not_published"}));
        for (index, &n) in order.iter().enumerate() {
            let before = if index == 0 {
                "not_committed"
            } else {
                "partial"
            };
            assert_eq!(reconcile(&log, &mut rows).unwrap(), before);
            let mut wrong = log.clone();
            wrong.push(event("publishing", order[(index + 1) % order.len()]));
            assert!(reconcile(&wrong, &mut rows).is_err());
            log.push(event("publishing", n));
            assert_eq!(reconcile(&log, &mut rows).unwrap(), before);
            rows[index]["state"] = json!("published");
            let visible = if index + 1 == order.len() {
                "indeterminate"
            } else {
                "partial"
            };
            assert_eq!(reconcile(&log, &mut rows).unwrap(), visible);
            for (i, row) in rows.iter().enumerate() {
                assert_eq!(row["publication_attempted"], i <= index);
                assert_eq!(row["publication_confirmed"], i < index);
            }
            log.push(event("published", n));
        }
        assert_eq!(reconcile(&log, &mut rows).unwrap(), "verified");
        for row in &rows {
            assert_eq!(row["publication_confirmed"], true);
        }
        rows[2]["state"] = json!("not_published");
        assert!(reconcile(&log, &mut rows).is_err());
    }
}
