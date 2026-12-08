#[unsafe(no_mangle)]
pub extern "C" fn arara_print_int(value: i64) {
    println!("{value}");
}
