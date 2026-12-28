use serde_json::json;
use std::fs;
use trame::{
    digest,
    proposal::{edit, graph, preview},
};
#[test]
fn rejects_stale_edits_and_rechecks_callers() {
    let s =
        "type V = finite(0,20)\nfn pick(x:V,y:V)->_=x\nfn f(x:V,y:V)->_=pick(x,y)\ncase f(2,3)=2";
    let input = |code: &str| {
        serde_json::from_value(
            json!({"base":digest(s),"name":"pick","action":"replace","code":code}),
        )
        .unwrap()
    };
    assert!(preview(s, input("fn pick(x:V,y:V)->_=y")).is_err());
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("f.trame");
    let r = d.path().join("patch.json");
    fs::write(&p, s).unwrap();
    fs::write(
        &r,
        json!({"base":digest(s),"name":"pick","action":"cases"}).to_string(),
    )
    .unwrap();
    let row = edit(&p, &r, None).unwrap();
    let approved = row["digest"].as_str().unwrap();
    assert!(edit(&p, &r, Some("not-reviewed")).is_err());
    assert_eq!(fs::read_to_string(&p).unwrap(), s);
    edit(&p, &r, Some(approved)).unwrap();
    assert_eq!(digest(fs::read(&p).unwrap()), approved);
    assert!(edit(&p, &r, Some(approved)).is_err());
}
#[test]
fn propose_block_code_without_running_io() {
    let s =
        "fn f(x: Num) -> Num {x}\nfn main(){ print(f(2)); print(read(\"must-not-be-opened\")); }";
    let row = graph(s, Some("f")).unwrap();
    assert_eq!(row["impacted"], json!(["f", "main"]));
    let input = |code: &str| {
        serde_json::from_value(json!({"base":digest(s),"name":"f","action":"replace","code":code}))
            .unwrap()
    };
    assert!(preview(s, input("fn f(x: Num)->Num { x+1 }")).is_ok());
    assert!(preview(s, input("fn f(x: Text)->Text { x }")).is_err());
    assert!(preview(s, input("fn f(x: Num)->Num { x } fn g(){}")).is_err());
}
