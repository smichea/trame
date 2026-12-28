//! Prebuilt support library. Trame links it into standalone programs.
#[path="../src/application/runtime.rs"]
mod runtime;
use std::{cell::RefCell,ffi::{CStr,c_char},process};
use runtime::{Machine,Val,Op};
thread_local!{static VM:RefCell<Machine>=RefCell::new(Machine::default());}
fn fail(message:&str)->!{
 eprintln!("Trame: {message}");
 process::exit(2)
}
#[unsafe(no_mangle)]
pub extern "C" fn tm_op(code:u32,arg:usize){
 let op=Op::from_code(code).unwrap_or_else(||fail("bad operation"));
 VM.with(|m|m.borrow_mut().step(op,arg).unwrap_or_else(|e|fail(&e)));
}
#[unsafe(no_mangle)]
pub extern "C" fn tm_condition()->u32{
 VM.with(|m|u32::from(m.borrow_mut().branch().unwrap_or_else(|e|fail(&e))))
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tm_literal(ptr:*const u8,len:usize){
 // SAFETY: the compiler emits a read-only UTF-8 data object with this length.
 let data=unsafe{std::slice::from_raw_parts(ptr,len)};
 let s=std::str::from_utf8(data).unwrap_or_else(|_|fail("invalid literal"));
 VM.with(|m|m.borrow_mut().values.push(Val::Text(s.into())));
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tm_arguments(argc:i32,argv:*const *const c_char){
 // SAFETY: argc and argv come directly from the process entry point.
 let args=unsafe{std::slice::from_raw_parts(argv,argc as usize)};
 VM.with(|m|m.borrow_mut().args=args.iter().skip(1).map(|p|{
     // SAFETY: the OS terminates each argument with a zero byte.
     unsafe{CStr::from_ptr(*p)}.to_string_lossy().into_owned()
 }).collect())
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tm_parse(arg:*const c_char,lo:f64,hi:f64)->f64{
 // SAFETY: the generated entry point verifies argc before reading argv.
 let s=unsafe{CStr::from_ptr(arg)}.to_str().unwrap_or_else(|_|fail("invalid argument"));
 let n=s.parse::<f64>().unwrap_or_else(|_|fail("expected a number"));
 if !(n>=lo && n<=hi && (n.is_finite()||s=="inf")){fail("argument outside domain")}
 n
}
#[unsafe(no_mangle)]
pub extern "C" fn tm_output(n:f64){
 if n.is_nan(){println!("none")}else{println!("{n}")}
}
