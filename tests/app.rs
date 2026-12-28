use std::process::Command;
use trame::application::Application;
#[test]
fn arrays_records_specialization_and_copy_on_write() {
    let r = Command::new(env!("CARGO_BIN_EXE_trame"))
        .args(["app", "run", "examples/collections.trame"])
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(r.stdout, b"new=12\n12\n");
    Application::compile(
        "fn main(){let mut x=0;while x<4{x=x+1;} check(x==4 && (true || 1/0==0));}",
    )
    .unwrap()
    .run(&[])
    .unwrap();
}
#[test]
fn rejects_bad_types_and_traps_bad_values() {
    for body in [
        "let x=[1,true];",
        "let x=[1]; x[0]=1;",
        "let x=1; x=2;",
        "let mut x=[1];push(x,false);",
        "let z=if true {1}else{false};",
        "print(f(2,true));",
        "let x=3; print(x.a);",
    ] {
        assert!(
            Application::compile(&format!("fn f<T>(x:T,y:T)->T{{x}} fn main(){{{body}}}")).is_err(),
            "{body}"
        );
    }
    for e in ["[1][1]", "[2][-1]", "1/0", "sqrt(-1)", "[0][0.5]"] {
        let src = format!("fn main(){{print({e});}}");
        assert!(Application::compile(&src).unwrap().run(&[]).is_err());
    }
}
