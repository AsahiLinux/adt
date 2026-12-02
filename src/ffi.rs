// SPDX-License-Identifier: GPL-2.0-or-later

#![allow(clippy::missing_safety_doc)]

/// C FFI interface for the ADT parsing library
///
/// The C FFI has several limitations. Given the lack of lifetimes and ownership rules, the
/// assumed lifetime and mutability of the ADT is always &'static mut, and the caller is
/// responsible for preventing lifetime issues and race conditions.
use core::ffi::*;
use core::ops::Deref;

use crate::*;

// This is unstable in core::ffi, let's just declare it ourselves
#[allow(non_camel_case_types)]
pub type c_size_t = usize;

/// A handle to an ADT, containing all information required to reconstruct the ADT object
/// This needs the ADT size in addition to the base, since this is needed to create a slice.
#[repr(C)]
pub struct ADTHandle {
    base: *mut u8,
    size: c_size_t,
}

impl Deref for ADTHandle {
    type Target = ADT;
    fn deref(&self) -> &'static ADT {
        let slice = unsafe { core::slice::from_raw_parts(self.base, self.size) };
        ADT::ref_from_bytes(slice).unwrap()
    }
}

impl ADTHandle {
    unsafe fn as_mut(&self) -> &'static mut ADT {
        let slice = unsafe { core::slice::from_raw_parts_mut(self.base, self.size) };
        ADT::mut_from_bytes(slice).unwrap()
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn adt_check_header(adt: *const ADTHandle) -> c_int {
    let slice = unsafe { core::slice::from_raw_parts((*adt).base, (*adt).size) };
    match ADT::from_slice(slice) {
        Ok(_) => 0,
        Err(e) => e as c_int,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn adt_first_property_offset(adt: *const ADTHandle, offset: c_int) -> c_int {
    let adt = unsafe { &*adt };
    let n = match adt.node_from_offset(offset as usize) {
        Ok(n) => n,
        Err(e) => return e as c_int,
    };
    let p = match n.properties().next().unwrap() {
        Ok(n) => n,
        Err(e) => return e as c_int,
    };
    adt.property_offset(p) as c_int
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn adt_next_property_offset(adt: *const ADTHandle, offset: c_int) -> c_int {
    let adt = unsafe { &*adt };

    let mut it = ADTPropertiesIterator {
        remaining: 2,
        rest: &adt.0[offset as usize..],
    };
    match it.next() {
        Some(Ok(_)) => {}
        Some(Err(e)) => return e as c_int,
        None => unreachable!(),
    };
    let p = match it.next() {
        Some(Ok(p)) => p,
        Some(Err(e)) => return e as c_int,
        None => unreachable!(),
    };
    adt.property_offset(p) as c_int
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn adt_first_child_offset(adt: *const ADTHandle, offset: c_int) -> c_int {
    let adt = unsafe { &*adt };
    let n = match adt.node_from_offset(offset as usize) {
        Ok(n) => n,
        Err(e) => return e as c_int,
    };
    match n.first_child() {
        Ok(c) => adt.node_offset(&c) as c_int,
        Err(e) => e as c_int,
    }
}

// Unsupported: adt_next_sibling_offset
#[unsafe(no_mangle)]
pub unsafe extern "C" fn adt_next_sibling_offset(adt: *const ADTHandle, offset: c_int) -> c_int {
    let adt = unsafe { &*adt };
    let n = match adt.node_from_offset(offset as usize) {
        Ok(n) => n,
        Err(e) => return e as c_int,
    };
    let n = match n.next_sibling() {
        Ok(n) => n,
        Err(e) => return e as c_int,
    };
    adt.node_offset(&n) as c_int
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn adt_get_child_count(adt: *const ADTHandle, offset: c_int) -> c_int {
    let adt = unsafe { &*adt };
    let n = match adt.node_from_offset(offset as usize) {
        Ok(n) => n,
        Err(e) => return e as c_int,
    };
    n.header.child_count as c_int
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn adt_get_property_count(adt: *const ADTHandle, offset: c_int) -> c_int {
    let adt = unsafe { &*adt };
    let n = match adt.node_from_offset(offset as usize) {
        Ok(n) => n,
        Err(e) => return e as c_int,
    };
    n.header.property_count as c_int
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn adt_get_property_by_offset(
    adt: *const ADTHandle,
    offset: c_int,
) -> *const c_void {
    let adt = unsafe { &*adt };
    match adt.property_from_offset(offset as usize) {
        Ok(p) => p as *const ADTProperty as *const c_void,
        Err(_) => core::ptr::null(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn adt_get_property(
    adt: *const ADTHandle,
    offset: c_int,
    name: *const c_char,
) -> *const c_void {
    let adt = unsafe { &*adt };
    let strname: &str = unsafe { CStr::from_ptr(name).to_str().unwrap() };
    let n = match adt.node_from_offset(offset as usize) {
        Ok(n) => n,
        Err(_) => return core::ptr::null(),
    };
    match n.named_prop(strname) {
        Ok(p) => p as *const ADTProperty as *const c_void,
        Err(_) => core::ptr::null(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn adt_getprop(
    adt: *const ADTHandle,
    offset: c_int,
    name: *const c_char,
    lenp: *mut c_uint,
) -> *const c_void {
    let adt = unsafe { &*adt };
    let strname: &str = unsafe { CStr::from_ptr(name).to_str().unwrap() };
    let n = match adt.node_from_offset(offset as usize) {
        Ok(n) => n,
        Err(_) => return core::ptr::null(),
    };
    match n.named_prop(strname) {
        Ok(p) => {
            if !lenp.is_null() {
                unsafe {
                    *lenp = p.size;
                }
            }
            &p.value as *const [u8] as *const c_void
        }
        Err(_) => core::ptr::null(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn adt_getprop_by_offset(
    adt: *const ADTHandle,
    offset: c_int,
    namep: *mut *const c_char,
    lenp: *mut c_uint,
) -> *const c_void {
    let adt = unsafe { &*adt };
    match adt.property_from_offset(offset as usize) {
        Ok(p) => {
            if !namep.is_null() {
                unsafe {
                    *namep = &p.name as *const c_char;
                }
            }
            if !lenp.is_null() {
                unsafe {
                    *lenp = p.size;
                }
            }
            &p.value as *const [u8] as *const c_void
        }
        Err(_) => core::ptr::null(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn adt_setprop(
    adt: *const ADTHandle,
    offset: c_int,
    name: *const c_char,
    val: *const c_void,
    len: *const c_size_t,
) -> c_int {
    let adt = unsafe { (&*adt).as_mut() };
    let strname: &str = unsafe { CStr::from_ptr(name).to_str().unwrap() };
    let buf = unsafe { core::slice::from_raw_parts(val as *const u8, len as usize) };
    let mut n = match adt.node_from_offset_mut(offset as usize) {
        Ok(n) => n,
        Err(e) => return e as c_int,
    };
    match n.named_prop(strname).and_then(|p| p.set(buf)) {
        Ok(()) => len as c_int,
        Err(e) => e as c_int,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn adt_subnode_offset(
    adt: *const ADTHandle,
    offset: c_int,
    name: *const c_char,
) -> c_int {
    let adt = unsafe { &*adt };
    let strname: &str = unsafe { CStr::from_ptr(name).to_str().unwrap() };
    let n = match adt.node_from_offset(offset as usize) {
        Ok(n) => n,
        Err(e) => return e as c_int,
    };
    match n.subnode_by_name(strname) {
        Ok(n) => adt.node_offset(&n) as c_int,
        Err(e) => e as c_int,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn adt_is_compatible(
    adt: *const ADTHandle,
    offset: c_int,
    compat: *const c_char,
) -> bool {
    let adt = unsafe { &*adt };
    let strcompat: &str = unsafe { CStr::from_ptr(compat).to_str().unwrap() };
    adt.node_from_offset(offset as usize)
        .unwrap()
        .is_compatible(strcompat)
        .unwrap()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn adt_is_compatible_at(
    adt: *const ADTHandle,
    offset: c_int,
    compat: *const c_char,
    index: usize,
) -> bool {
    let adt = unsafe { &*adt };
    let strcompat: &str = unsafe { CStr::from_ptr(compat).to_str().unwrap() };
    adt.node_from_offset(offset as usize)
        .unwrap()
        .compatible(index)
        .unwrap()
        == strcompat
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn adt_get_name(adt: *const ADTHandle, offset: c_int) -> *const c_char {
    let adt = unsafe { &*adt };
    let n = match adt.node_from_offset(offset as usize) {
        Ok(n) => n,
        Err(_) => return core::ptr::null(),
    };
    match n.name() {
        Ok(s) => s.as_ptr() as *const c_char,
        Err(_) => core::ptr::null(),
    }
}

// adt_getprop_copy
#[unsafe(no_mangle)]
pub unsafe extern "C" fn adt_getprop_copy(
    adt: *const ADTHandle,
    offset: c_int,
    name: *const c_char,
    out: *mut c_void,
    len: c_size_t,
) -> c_int {
    let adt = unsafe { &*adt };
    let strname: &str = unsafe { CStr::from_ptr(name).to_str().unwrap() };
    let n = match adt.node_from_offset(offset as usize) {
        Ok(n) => n,
        Err(e) => return e as c_int,
    };

    let p = match n.named_prop(strname) {
        Ok(prop) => prop,
        Err(e) => return e as c_int,
    };

    if p.size as usize > len {
        return AdtError::BadLength as c_int;
    }

    unsafe {
        core::ptr::copy_nonoverlapping(p.value_slice().as_ptr(), out as *mut u8, p.size as usize);
    }

    p.size as c_int
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn adt_path_offset_trace(
    adt: *const ADTHandle,
    path: *const c_char,
    offsets: *mut i32,
) -> c_int {
    let adt = unsafe { &*adt };
    let strpath: &str = unsafe { CStr::from_ptr(path).to_str().unwrap() };

    match adt.node_path_trace(strpath) {
        Ok(t) => {
            if !offsets.is_null() {
                let mut i = 0;
                for r in &t.trace {
                    unsafe {
                        *offsets.add(i) = *r as i32;
                    }
                    i += 1;
                }
                unsafe {
                    *offsets.add(i) = 0;
                }
            }
            *t.trace.iter().last().unwrap() as c_int
        }
        Err(e) => e as c_int,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn adt_path_offset(adt: *const ADTHandle, path: *const c_char) -> c_int {
    let adt = unsafe { &*adt };
    let strpath: &str = unsafe { CStr::from_ptr(path).to_str().unwrap() };
    match adt.node_path(strpath) {
        Ok(n) => adt.node_offset(&n) as c_int,
        Err(e) => e as c_int,
    }
}

impl ADT {
    unsafe fn trace_from_offsets(&self, offsets: *mut i32) -> Result<ADTNodeTrace<'_>, AdtError> {
        // Unlike adt_path_offset_trace(), we need to know
        // the exact number of nodes in the path.
        if unsafe { *offsets } == 0 {
            return Err(AdtError::BadOffset);
        }

        let mut n_offs = 0;
        while unsafe { *offsets.add(n_offs) } != 0 {
            n_offs += 1;
        }

        let mut t: ArrayVec<_, _> = Default::default();
        for o in 0..n_offs {
            t.try_push(unsafe { *offsets.add(o) } as usize)
                .map_err(|_| AdtError::BadPath)?;
        }
        Ok(ADTNodeTrace {
            container: self,
            trace: t,
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn adt_get_reg(
    adt: *const ADTHandle,
    offsets: *mut i32,
    prop: *const c_char,
    i: c_int,
    paddr: *mut u64,
    psize: *mut u64,
) -> c_int {
    let adt = unsafe { &*adt };
    let strname: &str = unsafe { CStr::from_ptr(prop).to_str().unwrap() };

    let trace = match unsafe { adt.trace_from_offsets(offsets) } {
        Ok(t) => t,
        Err(e) => return e as c_int,
    };

    match trace.get_reg(strname, i) {
        Ok((addr, size)) => {
            if !paddr.is_null() {
                unsafe {
                    *paddr = addr;
                }
            }
            if !psize.is_null() {
                unsafe {
                    *psize = size;
                }
            }
            0
        }
        Err(e) => e as c_int,
    }
}

fn str_to_buf_with_nul(string: &str, buf: *mut c_void, buf_size: usize) -> c_int {
    if string.len() >= buf_size {
        return AdtError::BadLength as _;
    }

    unsafe {
        core::ptr::copy_nonoverlapping(string.as_ptr(), buf as *mut u8, string.len());
        *((buf as *mut u8).add(string.len())) = b'\0';
    }

    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn adt_get_segment_name(
    adt: *const ADTHandle,
    offset: c_int,
    index: c_uint,
    out: *mut c_void,
    len: c_size_t,
) -> c_int {
    let adt = unsafe { &*adt };
    let node = match adt.node_from_offset(offset as usize) {
        Ok(n) => n,
        Err(e) => return e as c_int,
    };

    let prop = match node.named_prop("segment-names") {
        Ok(n) => n,
        Err(e) => return e as c_int,
    };

    let slice = prop.value_slice();
    let segment_names = match str::from_utf8(slice) {
        Ok(s) => s,
        Err(_) => return AdtError::BadValue as c_int,
    };

    let name = match segment_names.split(";").nth(index as usize) {
        Some(n) => n,
        None => return AdtError::BadValue as c_int,
    };

    str_to_buf_with_nul(name, out, len)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn adt_find_carveout_region(
    adt: *const ADTHandle,
    offset: c_int,
    paddr: u64,
    size: u64,
) -> c_int {
    let adt = unsafe { &*adt };
    let node = match adt.node_from_offset(offset as usize) {
        Ok(n) => n,
        Err(e) => return e as c_int,
    };
    match node.carveout_region_num(paddr, size) {
        Ok(v) => v as c_int,
        Err(e) => e as c_int,
    }
}
