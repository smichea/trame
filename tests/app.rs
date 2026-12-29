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
#[test]
fn type_checks_unused_records_and_generic_signatures() {
    for decl in [
        "struct Bad { value: Missing }",
        "struct Bad { value: Array<Array<Unknown>> }",
        "struct Bad { value: Num<> }",
        "struct Bad<T> { value: T<Num> }",
        "struct Bad<T> { value: Array<Num> }",
        "struct Bad<T:> { value: T }",
        "struct Bad<T> { value: T } struct Other { b: Bad }",
        "fn bad<T>(x: T, x: T) -> T { x }",
        "fn bad<T>(x: T, y: Missing) -> T { x }",
        "fn bad<T>(x: T) -> Array<Num, Text> { [0] }",
        "fn bad<T>(x: T) -> Missing { x }",
        "fn bad<T, U>(x: T) -> U { x }",
        "fn bad<T>(mut x: T) -> T { x }",
    ] {
        assert!(
            Application::compile(&format!("{decl}\nfn main() {{}}")).is_err(),
            "{decl}"
        );
    }
}

#[test]
fn long_forward_references_have_finite_layout() {
    let mut source = String::new();
    for i in 0..512 {
        source.push_str(&format!("struct S{i} {{ x: S{} }}\n", i + 1));
    }
    source.push_str("struct S512 { x: Num } fn main() {}");
    Application::compile(&source).unwrap();
}

#[test]
fn detects_value_cycles_through_generic_fields_and_allows_array_indirection() {
    for decl in [
        "struct Bad { value: Bad }",
        "struct A { b: B } struct B { a: A }",
        "struct Cell<T> { value: T } struct Bad { nested: Cell<Cell<Bad>> }",
        "struct Bad<T> { inner: Bad<Array<T>> }",
    ] {
        let err = Application::compile(&format!("{decl}\nfn main() {{}}"))
            .err()
            .unwrap();
        assert!(
            format!("{err:#}").contains("recursive record by value"),
            "{err:#}"
        );
    }
    Application::compile(
        r#"
        struct Node { value: Num, children: Children<Node> }
        struct Children<T> { items: Array<T> }
        struct Cell<T> { value: T }
        fn extract<T>(x: Cell<Cell<T>>) -> T { x.value.value }
        fn main() {
            let none: Array<Node> = [];
            let leaf = Node { value: 7, children: Children { items: none } };
            let root = Node { value: 8, children: Children { items: [leaf] } };
            let pair: Cell<Cell<Node>> = Cell { value: Cell { value: root } };
            check(extract(pair).children.items[0].value == 7);
        }
    "#,
    )
    .unwrap()
    .run(&[])
    .unwrap();
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "host linker"]
fn compiler_and_static_apps_work_with_no_clang_or_rust_in_path() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    for tool in ["gcc", "ld"] {
        symlink(format!("/usr/bin/{tool}"), p.join(tool)).unwrap()
    }
    for (name, file, how, entry, args, expected) in [
        (
            "collections",
            "examples/collections.trame",
            "app",
            "build",
            vec![],
            b"new=12\n12\n".to_vec(),
        ),
        (
            "budget",
            "examples/budget.trame",
            "native",
            "frame",
            vec!["12", "4"],
            b"8\n".to_vec(),
        ),
    ] {
        let mut c = Command::new(env!("CARGO_BIN_EXE_trame"));
        c.env("PATH", p).env("XDG_CACHE_HOME", p);
        if how == "app" {
            c.args(["app", entry, file]);
        } else {
            c.args(["native", file, entry]);
        }
        let out = c.arg(p.join(name)).arg("--static").output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let run = Command::new(p.join(name))
            .env_clear()
            .args(args)
            .output()
            .unwrap();
        assert!(run.status.success());
        assert_eq!(run.stdout, expected);
    }
}
