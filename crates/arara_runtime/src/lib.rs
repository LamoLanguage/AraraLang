#[unsafe(no_mangle)]
pub extern "C" fn arara_print_int(value: i64) {
    println!("{value}");
}

#[unsafe(no_mangle)]
pub extern "C" fn arara_print_bool(value: i8) {
    if value != 0 {
        println!("true");
    } else {
        println!("false");
    }
}
