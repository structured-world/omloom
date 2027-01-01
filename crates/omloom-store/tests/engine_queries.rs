#![cfg(feature = "std")]

use coordinode_core::graph::types::Value;
use coordinode_embed::Database;

type TestResult = Result<(), Box<dyn std::error::Error>>;

// Prefix-scoped current reads must correlate a range predicate to each root.
#[test]
fn disk_queries_correlate_namespace_ranges() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut db = Database::open(dir.path())?;
    db.execute_cypher("CREATE UNIQUE INDEX range_key ON :RangeRow(key)")?;
    db.execute_cypher("CREATE (:RangeRow {key:'asset/one', parent:'assets', asset:'one', incarnation:'life'}), (:RangeRow {key:'network/one/life', parent:'networks', address_space:'space/life', ip_order:'4/c000020a'})")?;
    let rows = db.execute_cypher("MATCH (a:RangeRow {parent:'assets'}) WITH a, 'network/'+a.asset+'/'+a.incarnation AS scope_key OPTIONAL MATCH (ns:RangeRow) WHERE ns.key=scope_key WITH a, ns WHERE ns.address_space='space/life' AND ns.ip_order>='4/c0000200' AND ns.ip_order<='4/c00002ff' RETURN a.key AS key")?;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].get("key"), Some(&Value::String("asset/one".into())));
    Ok(())
}

// Nullable search branches must keep a match from another visible typed field.
#[test]
fn disk_queries_preserve_three_valued_boolean_results() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut db = Database::open(dir.path())?;
    let rows = db.execute_cypher(
        "RETURN null OR true AS a, null AND false AS b, null OR false AS c, \
         null AND true AS d, NOT (null AND false) AS e",
    )?;
    assert_eq!(rows[0].get("a"), Some(&Value::Bool(true)));
    assert_eq!(rows[0].get("b"), Some(&Value::Bool(false)));
    assert_eq!(rows[0].get("c"), Some(&Value::Null));
    assert_eq!(rows[0].get("d"), Some(&Value::Null));
    assert_eq!(rows[0].get("e"), Some(&Value::Bool(true)));
    Ok(())
}

// Ranking asks for each row whether a related record exists and chooses by the answer, so
// the answer must be a value of its row that a later CASE can use.
#[test]
fn disk_queries_project_the_existence_of_related_rows() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut db = Database::open(dir.path())?;
    db.execute_cypher("CREATE (:Owner {key:'one'}), (:Owner {key:'two'}), (:Fact {owner:'one'})")?;
    let rows = db.execute_cypher(
        "MATCH (a:Owner) WITH a, (a.key='one' AND EXISTS { MATCH (f:Fact) WHERE f.owner=a.key }) AS known \
         WITH a, CASE WHEN known THEN 1 ELSE 0 END AS rank RETURN a.key AS key, rank ORDER BY key",
    )?;
    let ranks: Vec<_> = rows.iter().map(|row| row.get("rank")).collect();
    assert_eq!(ranks, [Some(&Value::Int(1)), Some(&Value::Int(0))]);
    Ok(())
}

// Conditional network/group keys must correlate per asset, before and after reopen.
#[test]
fn disk_queries_correlate_case_in_and_subscript_keys() -> TestResult {
    for indexed in [false, true] {
        let dir = tempfile::tempdir()?;
        let mut db = Database::open(dir.path())?;
        if indexed {
            db.execute_cypher("CREATE UNIQUE INDEX om_query_key ON :OmQuery(key)")?;
        }
        db.execute_cypher("CREATE (:OmQuery {key:'group/one'}), (:OmQuery {key:'network/two'})")?;
        drop(db);
        let mut db = Database::open(dir.path())?;
        for expression in [
            "CASE e WHEN 1 THEN 'group/one' WHEN 2 THEN 'network/two' END",
            "CASE WHEN e IN [1] THEN 'group/one' WHEN e IN [2] THEN 'network/two' END",
            "['group/one','network/two','missing'][e-1]",
        ] {
            let rows = db.execute_cypher(&format!(
                "UNWIND [1,2,3] AS e MATCH (n:OmQuery) WHERE n.key={expression} \
                 RETURN n.key AS key ORDER BY key"
            ))?;
            assert_eq!(
                rows.iter().map(|r| r.get("key")).collect::<Vec<_>>(),
                vec![
                    Some(&Value::String("group/one".into())),
                    Some(&Value::String("network/two".into()))
                ],
                "indexed={indexed}, expression={expression}"
            );
        }
    }
    Ok(())
}
