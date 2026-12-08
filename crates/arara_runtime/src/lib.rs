use std::slice;
use std::str;
use std::sync::atomic::{AtomicUsize, Ordering};

static LIVE_ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

#[repr(C)]
pub struct RcHeader {
    pub rc: usize,
    pub drop_fn: unsafe extern "C" fn(*mut RcHeader),
}

#[repr(C)]
struct AraraStr {
    header: RcHeader,
    data: String,
}

#[repr(C)]
struct AraraList {
    header: RcHeader,
    elem_is_rc: bool,
    items: Vec<u64>,
}

#[repr(C)]
struct AraraStruct {
    header: RcHeader,
    rc_flags: *const u8,
    fields: Vec<u64>,
}

unsafe extern "C" fn drop_str(hdr: *mut RcHeader) {
    unsafe {
        drop(Box::from_raw(hdr.cast::<AraraStr>()));
    }
    LIVE_ALLOCATIONS.fetch_sub(1, Ordering::Relaxed);
}

unsafe extern "C" fn drop_list(hdr: *mut RcHeader) {
    unsafe {
        let list = Box::from_raw(hdr.cast::<AraraList>());
        if list.elem_is_rc {
            for item in list.items {
                arara_rc_release(item as *mut RcHeader);
            }
        }
    }
    LIVE_ALLOCATIONS.fetch_sub(1, Ordering::Relaxed);
}

unsafe extern "C" fn drop_struct(hdr: *mut RcHeader) {
    unsafe {
        let s = Box::from_raw(hdr.cast::<AraraStruct>());
        if !s.rc_flags.is_null() {
            for (idx, val) in s.fields.into_iter().enumerate() {
                if *s.rc_flags.add(idx) != 0 {
                    arara_rc_release(val as *mut RcHeader);
                }
            }
        }
    }
    LIVE_ALLOCATIONS.fetch_sub(1, Ordering::Relaxed);
}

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

/// # Safety
/// `s` must be a valid pointer to an `AraraStr` allocated by this runtime.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arara_print_str(s: *mut RcHeader) {
    if s.is_null() {
        println!();
        return;
    }
    let str_obj = unsafe { &*s.cast::<AraraStr>() };
    println!("{}", str_obj.data);
}

/// # Safety
/// `ptr` must be null or a valid pointer to an object whose first field is `RcHeader`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arara_rc_retain(ptr: *mut RcHeader) {
    if ptr.is_null() {
        return;
    }
    unsafe {
        (*ptr).rc += 1;
    }
}

/// # Safety
/// `ptr` must be null or a valid pointer to an object whose first field is `RcHeader`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arara_rc_release(ptr: *mut RcHeader) {
    if ptr.is_null() {
        return;
    }
    unsafe {
        let rc = (*ptr).rc;
        debug_assert!(rc > 0, "double free detected in arara_rc_release");
        if rc <= 1 {
            let drop_fn = (*ptr).drop_fn;
            drop_fn(ptr);
        } else {
            (*ptr).rc = rc - 1;
        }
    }
}

fn alloc_str(data: String) -> *mut RcHeader {
    let boxed = Box::new(AraraStr {
        header: RcHeader {
            rc: 1,
            drop_fn: drop_str,
        },
        data,
    });
    LIVE_ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
    Box::into_raw(boxed).cast::<RcHeader>()
}

/// # Safety
/// `ptr` must point to `len` valid UTF-8 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arara_str_new(ptr: *const u8, len: usize) -> *mut RcHeader {
    if len == 0 || ptr.is_null() {
        return alloc_str(String::new());
    }
    let bytes = unsafe { slice::from_raw_parts(ptr, len) };
    let s = str::from_utf8(bytes).expect("compiler emitted invalid utf-8 literal");
    alloc_str(s.to_string())
}

/// # Safety
/// `a` and `b` must be valid `AraraStr` pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arara_str_concat(a: *mut RcHeader, b: *mut RcHeader) -> *mut RcHeader {
    let sa = if a.is_null() {
        ""
    } else {
        unsafe { &*a.cast::<AraraStr>() }.data.as_str()
    };
    let sb = if b.is_null() {
        ""
    } else {
        unsafe { &*b.cast::<AraraStr>() }.data.as_str()
    };
    let mut out = String::with_capacity(sa.len() + sb.len());
    out.push_str(sa);
    out.push_str(sb);
    alloc_str(out)
}

/// # Safety
/// `a` and `b` must be valid `AraraStr` pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arara_str_eq(a: *mut RcHeader, b: *mut RcHeader) -> i8 {
    let sa = if a.is_null() {
        ""
    } else {
        unsafe { &*a.cast::<AraraStr>() }.data.as_str()
    };
    let sb = if b.is_null() {
        ""
    } else {
        unsafe { &*b.cast::<AraraStr>() }.data.as_str()
    };
    i8::from(sa == sb)
}

/// # Safety
/// `s` must be a valid `AraraStr` pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arara_str_len(s: *mut RcHeader) -> i64 {
    if s.is_null() {
        return 0;
    }
    let str_obj = unsafe { &*s.cast::<AraraStr>() };
    str_obj.data.len() as i64
}

#[unsafe(no_mangle)]
pub extern "C" fn arara_int_to_str(value: i64) -> *mut RcHeader {
    alloc_str(value.to_string())
}

#[unsafe(no_mangle)]
pub extern "C" fn arara_bool_to_str(value: i8) -> *mut RcHeader {
    alloc_str(if value != 0 { "true" } else { "false" }.to_string())
}

#[unsafe(no_mangle)]
pub extern "C" fn arara_list_new(cap: usize, elem_is_rc: i8) -> *mut RcHeader {
    let boxed = Box::new(AraraList {
        header: RcHeader {
            rc: 1,
            drop_fn: drop_list,
        },
        elem_is_rc: elem_is_rc != 0,
        items: Vec::with_capacity(cap),
    });
    LIVE_ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
    Box::into_raw(boxed).cast::<RcHeader>()
}

/// # Safety
/// `list` must be a valid `AraraList` pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arara_list_len(list: *mut RcHeader) -> i64 {
    let list = unsafe { &*list.cast::<AraraList>() };
    list.items.len() as i64
}

/// # Safety
/// `list` must be a valid `AraraList` pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arara_list_get(list: *mut RcHeader, idx: i64) -> u64 {
    let list = unsafe { &*list.cast::<AraraList>() };
    if idx < 0 || (idx as usize) >= list.items.len() {
        eprintln!(
            "runtime error: list index {idx} out of bounds for length {}",
            list.items.len()
        );
        std::process::abort();
    }
    list.items[idx as usize]
}

/// # Safety
/// `list` must be a valid `AraraList` pointer with `rc >= 1`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arara_list_cow(list: *mut RcHeader) -> *mut RcHeader {
    let old = unsafe { &mut *list.cast::<AraraList>() };
    if old.header.rc <= 1 {
        return list;
    }
    let cloned_items = old.items.clone();
    if old.elem_is_rc {
        for &item in &cloned_items {
            unsafe { arara_rc_retain(item as *mut RcHeader) };
        }
    }
    let new_list = Box::new(AraraList {
        header: RcHeader {
            rc: 1,
            drop_fn: drop_list,
        },
        elem_is_rc: old.elem_is_rc,
        items: cloned_items,
    });
    old.header.rc -= 1;
    LIVE_ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
    Box::into_raw(new_list).cast::<RcHeader>()
}

/// # Safety
/// `list` must be a uniquely owned `AraraList` pointer (`rc == 1`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arara_list_push(list: *mut RcHeader, val: u64) {
    let list = unsafe { &mut *list.cast::<AraraList>() };
    list.items.push(val);
}

/// # Safety
/// `list` must be a uniquely owned `AraraList` pointer (`rc == 1`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arara_list_set(list: *mut RcHeader, idx: i64, val: u64) {
    let list = unsafe { &mut *list.cast::<AraraList>() };
    if idx < 0 || (idx as usize) >= list.items.len() {
        eprintln!(
            "runtime error: list index {idx} out of bounds for length {}",
            list.items.len()
        );
        std::process::abort();
    }
    let slot = &mut list.items[idx as usize];
    if list.elem_is_rc {
        let old = *slot;
        *slot = val;
        unsafe { arara_rc_release(old as *mut RcHeader) };
    } else {
        *slot = val;
    }
}

/// # Safety
/// `rc_flags` must be null (if `num_fields == 0`) or point to `num_fields` static bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arara_struct_new(
    num_fields: usize,
    rc_flags: *const u8,
) -> *mut RcHeader {
    let boxed = Box::new(AraraStruct {
        header: RcHeader {
            rc: 1,
            drop_fn: drop_struct,
        },
        rc_flags,
        fields: vec![0; num_fields],
    });
    LIVE_ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
    Box::into_raw(boxed).cast::<RcHeader>()
}

/// # Safety
/// `s` must be a valid `AraraStruct` pointer with `rc >= 1`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arara_struct_cow(s: *mut RcHeader) -> *mut RcHeader {
    let old = unsafe { &mut *s.cast::<AraraStruct>() };
    if old.header.rc <= 1 {
        return s;
    }
    let cloned_fields = old.fields.clone();
    if !old.rc_flags.is_null() {
        for (idx, &val) in cloned_fields.iter().enumerate() {
            if unsafe { *old.rc_flags.add(idx) } != 0 {
                unsafe { arara_rc_retain(val as *mut RcHeader) };
            }
        }
    }
    let new_struct = Box::new(AraraStruct {
        header: RcHeader {
            rc: 1,
            drop_fn: drop_struct,
        },
        rc_flags: old.rc_flags,
        fields: cloned_fields,
    });
    old.header.rc -= 1;
    LIVE_ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
    Box::into_raw(new_struct).cast::<RcHeader>()
}

/// # Safety
/// `s` must be a valid `AraraStruct` pointer and `idx < fields.len()`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arara_struct_get(s: *mut RcHeader, idx: usize) -> u64 {
    let s = unsafe { &*s.cast::<AraraStruct>() };
    s.fields[idx]
}

/// # Safety
/// `s` must be a uniquely owned `AraraStruct` pointer (`rc == 1`) and `idx < fields.len()`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arara_struct_set(s: *mut RcHeader, idx: usize, val: u64) {
    let s = unsafe { &mut *s.cast::<AraraStruct>() };
    let is_rc = !s.rc_flags.is_null() && unsafe { *s.rc_flags.add(idx) } != 0;
    let slot = &mut s.fields[idx];
    if is_rc {
        let old = *slot;
        *slot = val;
        unsafe { arara_rc_release(old as *mut RcHeader) };
    } else {
        *slot = val;
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn arara_live_allocations() -> i64 {
    LIVE_ALLOCATIONS.load(Ordering::Relaxed) as i64
}

/// Optional leak check invoked at the end of `main`; only reports when the
/// `ARARA_CHECK_LEAKS` environment variable is set.
#[unsafe(no_mangle)]
pub extern "C" fn arara_report_leaks() {
    if std::env::var_os("ARARA_CHECK_LEAKS").is_none() {
        return;
    }
    let live = LIVE_ALLOCATIONS.load(Ordering::Relaxed);
    if live != 0 {
        eprintln!("arara: warning: {live} reference-counted allocation(s) leaked at exit");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_cow_preserves_original_when_shared() {
        unsafe {
            let l1 = arara_list_new(2, 0);
            arara_list_push(l1, 10);
            arara_list_push(l1, 20);
            arara_rc_retain(l1);
            assert_eq!((*l1).rc, 2);

            let l2 = arara_list_cow(l1);
            assert_ne!(l1, l2);
            assert_eq!((*l1).rc, 1);
            assert_eq!((*l2).rc, 1);

            arara_list_set(l2, 0, 99);
            assert_eq!(arara_list_get(l1, 0), 10);
            assert_eq!(arara_list_get(l2, 0), 99);

            arara_rc_release(l1);
            arara_rc_release(l2);
        }
    }

    #[test]
    fn struct_cow_and_nested_rc_drop() {
        unsafe {
            let flags = [1u8, 0u8];
            let s1 = arara_struct_new(2, flags.as_ptr());
            let name = arara_str_new(b"Ana".as_ptr(), 3);
            arara_struct_set(s1, 0, name as u64);
            arara_struct_set(s1, 1, 30);

            arara_rc_retain(s1);
            let s2 = arara_struct_cow(s1);
            assert_ne!(s1, s2);
            assert_eq!((*name).rc, 2);

            let new_name = arara_str_new(b"Bob".as_ptr(), 3);
            arara_struct_set(s2, 0, new_name as u64);
            assert_eq!((*name).rc, 1);
            assert_eq!((*new_name).rc, 1);

            arara_rc_release(s1);
            arara_rc_release(s2);
        }
    }
}
