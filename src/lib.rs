// SPDX-License-Identifier: GPL-2.0-or-later

#![cfg_attr(not(test), no_std)]

#[cfg(feature = "ffi")]
pub mod ffi;

use core::ffi::*;
use core::mem::size_of;

use arrayvec::ArrayVec;
use zerocopy::{FromBytes, IntoBytes};
use zerocopy_derive::{FromBytes, Immutable, IntoBytes, KnownLayout};

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum AdtError {
    #[error("Not found")]
    NotFound = -1,
    #[error("Bad offset")]
    BadOffset = -4,
    #[error("Bad path")]
    BadPath = -5,
    #[error("Bad #cells")]
    BadNCells = -14,
    #[error("Bad value")]
    BadValue = -15,
    #[error("Bad length")]
    BadLength = -20,
}

const ADT_ALIGN: usize = 4;
const ADT_MAX_DEPTH: usize = 8;

/// Bit indicating this property needs to be filled with a device-specific value by iBoot
const ADT_TEMPLATE: usize = 0x80000000;

/// Size of the property name field
const ADT_PROPERTY_NAME_SIZE: usize = 32;

/// Maximum property value size
const ADT_MAX_PROPERTY_SIZE: usize = (1 << 20) - 1;

#[repr(C)]
#[derive(FromBytes, IntoBytes, KnownLayout, Immutable)]
pub struct ADT([u8]);

fn align(u: usize) -> usize {
    (u + (ADT_ALIGN - 1)) & !(ADT_ALIGN - 1)
}

impl<'a> From<ADTNodeTrace<'a>> for ADTNodeRef<'a> {
    fn from(t: ADTNodeTrace<'a>) -> Self {
        t.container
            .node_from_offset(t.trace.into_iter().next_back().unwrap_or(0))
            .unwrap()
    }
}

fn check_node(header: &ADTNodeHeader) -> Result<(), AdtError> {
    if header.property_count > 2048 || header.property_count == 0 || header.child_count > 2048 {
        return Err(AdtError::BadOffset);
    }

    Ok(())
}

fn node_from_slice(slice: &[u8]) -> Result<ADTNodeRef<'_>, AdtError> {
    let (header, rest) = ADTNodeHeader::ref_from_prefix(slice).map_err(|_| AdtError::BadOffset)?;

    check_node(header)?;

    Ok(ADTNodeRef { header, rest })
}

fn node_from_slice_mut(slice: &mut [u8]) -> Result<ADTNodeRefMut<'_>, AdtError> {
    let (header, rest) = ADTNodeHeader::mut_from_prefix(slice).map_err(|_| AdtError::BadOffset)?;

    check_node(header)?;

    Ok(ADTNodeRefMut { header, rest })
}

fn check_property(slice: &[u8], prop: &ADTProperty) -> Result<(), AdtError> {
    if (prop.size as usize & !ADT_TEMPLATE) > ADT_MAX_PROPERTY_SIZE {
        return Err(AdtError::BadOffset);
    }

    if prop.size() > slice.len() {
        return Err(AdtError::BadOffset);
    }

    Ok(())
}

fn property_from_slice(slice: &[u8]) -> Result<(&ADTProperty, &[u8]), AdtError> {
    let (prop_no_value, _) =
        ADTProperty::ref_from_prefix(slice).map_err(|_| AdtError::BadOffset)?;
    check_property(slice, prop_no_value)?;
    ADTProperty::ref_from_prefix_with_elems(
        slice,
        align(prop_no_value.size as usize & !ADT_TEMPLATE),
    )
    .map_err(|_| AdtError::BadOffset)
}

fn property_from_slice_mut(slice: &mut [u8]) -> Result<(&mut ADTProperty, &mut [u8]), AdtError> {
    let (prop_no_value, _) =
        ADTProperty::ref_from_prefix(&*slice).map_err(|_| AdtError::BadOffset)?;
    check_property(slice, prop_no_value)?;
    ADTProperty::mut_from_prefix_with_elems(
        slice,
        align(prop_no_value.size as usize & !ADT_TEMPLATE),
    )
    .map_err(|_| AdtError::BadOffset)
}

impl ADT {
    pub fn from_slice(slice: &[u8]) -> Result<&Self, AdtError> {
        let adt = ADT::ref_from_bytes(slice).map_err(|_| AdtError::BadOffset)?;

        // assert root node validity
        adt.node_from_offset(0)?;

        Ok(adt)
    }

    pub fn from_slice_mut(slice: &mut [u8]) -> Result<&mut Self, AdtError> {
        let adt = ADT::mut_from_bytes(slice).map_err(|_| AdtError::BadOffset)?;

        // assert root node validity
        adt.node_from_offset(0)?;

        Ok(adt)
    }

    pub fn root(&self) -> ADTNodeRef<'_> {
        self.node_from_offset(0).unwrap()
    }

    pub fn root_mut(&mut self) -> ADTNodeRefMut<'_> {
        self.node_from_offset_mut(0).unwrap()
    }

    /// Get a reference to a node at a specified path, tracing the path to the
    /// desired node
    pub fn node_path_trace(&self, path: &str) -> Result<ADTNodeTrace<'_>, AdtError> {
        let mut b: ArrayVec<_, _> = Default::default();
        let mut p = path;
        let mut n = self.root();

        while {
            p = p.trim_start_matches('/');
            !p.is_empty()
        } {
            let (cursor, rest) = match p.find('/') {
                Some(pos) => p.split_at(pos),
                None => (p, ""),
            };

            n = n.subnode_by_name(cursor)?;
            b.try_push(self.node_offset(&n))
                .map_err(|_| AdtError::BadPath)?;
            p = rest;
        }

        Ok(ADTNodeTrace {
            container: self,
            trace: b,
        })
    }

    pub fn node_path(&self, path: &str) -> Result<ADTNodeRef<'_>, AdtError> {
        self.node_path_trace(path).map(Into::into)
    }

    pub fn node_path_mut(&mut self, path: &str) -> Result<ADTNodeRefMut<'_>, AdtError> {
        let t = self.node_path_trace(path)?;
        let offset = t.trace.into_iter().next_back().unwrap();
        let node = self.node_from_offset_mut(offset)?;
        Ok(node)
    }

    /// Returns a reference to the ADTNodeHeader at the given address
    fn node_from_offset(&self, offset: usize) -> Result<ADTNodeRef<'_>, AdtError> {
        node_from_slice(&self.0[offset..])
    }

    /// Returns a reference to the ADTNodeHeader at the given address
    fn node_from_offset_mut(&mut self, offset: usize) -> Result<ADTNodeRefMut<'_>, AdtError> {
        node_from_slice_mut(&mut self.0[offset..])
    }

    fn node_offset(&self, n: &ADTNodeRef) -> usize {
        self.0
            .element_offset(n.header.as_bytes().first().unwrap())
            .unwrap()
    }

    #[cfg(feature = "ffi")]
    fn property_from_offset(&self, offset: usize) -> Result<&ADTProperty, AdtError> {
        let (prop, _) = property_from_slice(&self.0[offset..])?;
        Ok(prop)
    }

    #[cfg(feature = "ffi")]
    fn property_offset(&self, p: &ADTProperty) -> usize {
        self.0
            .element_offset(p.as_bytes().first().unwrap())
            .unwrap()
    }
}

/// An ADT node consists of a header (the part described by the struct), packed
/// key:value properties, and subnodes. Properties are always before subnodes
/// in memory.
#[repr(C)]
#[derive(Debug, Copy, Clone, FromBytes, IntoBytes, Immutable, KnownLayout)]
pub struct ADTNodeHeader {
    property_count: u32,
    child_count: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct ADTNodeRef<'a> {
    header: &'a ADTNodeHeader,
    rest: &'a [u8],
}

pub struct ADTNodeRefMut<'a> {
    header: &'a ADTNodeHeader,
    rest: &'a mut [u8],
}

#[derive(Clone)]
pub struct ADTNodeTrace<'a> {
    container: &'a ADT,
    trace: ArrayVec<usize, ADT_MAX_DEPTH>,
}

impl PartialEq for ADTNodeRef<'_> {
    fn eq(&self, b: &ADTNodeRef<'_>) -> bool {
        core::ptr::eq(self.header.as_bytes(), b.header.as_bytes())
    }
}

/// An ADT property is simply a collection of bytes preceded by a header which
/// denotes its name and size in bytes (exclusive of the header).
#[repr(C, packed)]
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
pub struct ADTProperty {
    name: [u8; ADT_PROPERTY_NAME_SIZE],
    size: u32,
    value: [u8],
}

/// ADTPropertyStringIterator
#[derive(Debug)]
pub struct ADTPropertyStringIterator<'a> {
    value: &'a [u8],
}

impl<'a> Iterator for ADTPropertyStringIterator<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        match CStr::from_bytes_until_nul(self.value) {
            Ok(cs) => match cs.to_str() {
                Ok(s) => {
                    match self.value.iter().position(|&x| x == 0) {
                        Some(nul) => self.value = &self.value[(nul + 1)..],
                        None => self.value = &[],
                    }
                    Some(s)
                }
                Err(_) => {
                    self.value = &[];
                    None
                }
            },
            Err(_) => {
                self.value = &[];
                None
            }
        }
    }
}

/// ADTPropertiesIterator
pub struct ADTPropertiesIterator<'a> {
    remaining: usize,
    rest: &'a [u8],
}

impl<'a> Iterator for ADTPropertiesIterator<'a> {
    type Item = Result<&'a ADTProperty, AdtError>;

    fn next(&mut self) -> Option<Result<&'a ADTProperty, AdtError>> {
        let rest = core::mem::take(&mut self.rest);
        let remaining = core::mem::take(&mut self.remaining);

        if remaining < 1 {
            self.rest = rest;
            return None;
        }
        let (property, rest) = match property_from_slice(rest) {
            Ok(v) => v,
            Err(e) => return Some(Err(e)),
        };
        self.rest = rest;

        if remaining > 1 {
            self.remaining = remaining - 1;
        }

        Some(Ok(property))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl ExactSizeIterator for ADTPropertiesIterator<'_> {}

pub struct ADTPropertiesIteratorMut<'a> {
    remaining: usize,
    rest: &'a mut [u8],
}

impl<'a> Iterator for ADTPropertiesIteratorMut<'a> {
    type Item = Result<&'a mut ADTProperty, AdtError>;

    fn next(&mut self) -> Option<Result<&'a mut ADTProperty, AdtError>> {
        let rest = core::mem::take(&mut self.rest);
        let remaining = core::mem::take(&mut self.remaining);

        if remaining < 1 {
            return None;
        }
        let (property, rest) = match property_from_slice_mut(rest) {
            Ok(v) => v,
            Err(e) => return Some(Err(e)),
        };
        self.rest = rest;

        if remaining > 1 {
            self.remaining = remaining - 1;
        }

        Some(Ok(property))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl ExactSizeIterator for ADTPropertiesIteratorMut<'_> {}

/// Determine if an ADT node's name is equal to some string bounded by a length.
/// This is required to match the semantics expected when doing a full ADT path
/// trace.
fn node_names_equal(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }

    if b.contains('@') && a.as_bytes().get(b.len()) == Some(&b'@') {
        return true;
    }

    false
}

fn get_cells_u8(src: &[u8]) -> u64 {
    let mut val: u64 = 0;

    for chunk in src.rchunks_exact(4) {
        val = (val << 32) | (u32::from_le_bytes(chunk.try_into().unwrap()) as u64)
    }

    val
}

impl ADTNodeTrace<'_> {
    pub fn get_reg(&self, pname: &str, i: i32) -> Result<(u64, u64), AdtError> {
        let head = self.container.root();

        // Sanity check to make sure we have at least one node in the path
        if self.trace.is_empty() {
            return Err(AdtError::BadPath);
        }

        if self.trace[0] == 0 {
            return Err(AdtError::BadOffset);
        }

        let mut cursor: usize = self.trace.len() - 1;

        let mut node = self.container.node_from_offset(self.trace[cursor])?;

        let mut parent = {
            if cursor > 0 {
                self.container.node_from_offset(self.trace[cursor - 1])?
            } else {
                head
            }
        };

        let mut addr_cells = parent.named_prop("#address-cells")?.u32()?;

        let mut size_cells = parent.named_prop("#size-cells")?.u32()?;

        #[allow(clippy::manual_range_contains)]
        if addr_cells < 1 || addr_cells > 2 || size_cells > 2 {
            return Err(AdtError::BadNCells);
        }

        let reg = node.named_prop(pname)?;

        if reg.size == 0 {
            return Err(AdtError::NotFound);
        }

        let addr_len = addr_cells as usize * size_of::<u32>();
        let size_len = size_cells as usize * size_of::<u32>();
        let stride = addr_len + size_len;

        let entry = reg
            .value_slice()
            .get(i as usize * stride..)
            .and_then(|rest| rest.get(..stride))
            .ok_or(AdtError::BadValue)?;
        let (addr_bytes, size_bytes) = entry.split_at(addr_len);

        let mut addr = get_cells_u8(addr_bytes);
        let size = get_cells_u8(size_bytes);

        while parent != head {
            cursor -= 1;
            node = parent;
            parent = if cursor > 0 {
                self.container.node_from_offset(self.trace[cursor - 1])?
            } else {
                head
            };

            let ranges = match node.named_prop("ranges") {
                Ok(r) => r,
                Err(AdtError::NotFound) => break,
                Err(e) => return Err(e),
            };

            let paddr_cells = parent.named_prop("#address-cells")?.u32()?;

            #[allow(clippy::manual_range_contains)]
            if paddr_cells < 1 || paddr_cells > 2 || size_cells > 2 {
                return Err(AdtError::BadNCells);
            }

            let entry_size = (4 * (paddr_cells + addr_cells + size_cells)) as usize;
            let slice = ranges.value_slice();

            for range in slice.chunks_exact(entry_size) {
                let (ca_ref, remainder) = range.split_at(4 * addr_cells as usize);
                let (pa_ref, cs_ref) = remainder.split_at(4 * paddr_cells as usize);

                let child_addr = get_cells_u8(ca_ref);
                let parent_addr = get_cells_u8(pa_ref);
                let child_size = get_cells_u8(cs_ref);

                if addr >= child_addr && (addr + size) <= (child_addr + child_size) {
                    addr = addr - child_addr + parent_addr;
                    break;
                }
            }

            size_cells = parent.named_prop("#size-cells")?.u32()?;

            addr_cells = paddr_cells;
        }

        Ok((addr, size))
    }
}

impl<'a> ADTNodeRef<'a> {
    /// Walk the properties at the top of the current node's memory to arrive at
    /// the node immediately following it. This could be a child node or a sibling.
    /// Use the relevant wrappers for additional safety.
    fn next_node(&self) -> Result<ADTNodeRef<'a>, AdtError> {
        let mut p = self.properties();
        while p.next().transpose()?.is_some() {}
        node_from_slice(p.rest)
    }

    pub fn properties(&self) -> ADTPropertiesIterator<'a> {
        ADTPropertiesIterator {
            remaining: self.header.property_count as usize,
            rest: self.rest,
        }
    }

    /// Walk the properties at the top of the current node's memory to arrive at
    /// the first child node of the current node
    pub fn first_child(&self) -> Result<ADTNodeRef<'a>, AdtError> {
        if self.header.child_count < 1 {
            return Err(AdtError::NotFound);
        }

        self.next_node()
    }

    /// Searches the node for a property with the given name, and returns it if
    /// found.
    pub fn named_prop(&self, name: &str) -> Result<&'a ADTProperty, AdtError> {
        for p in self.properties() {
            let p = p?;
            if p.name() == name {
                return Ok(p);
            }
        }
        Err(AdtError::NotFound)
    }

    pub fn name(&self) -> Result<&str, AdtError> {
        self.named_prop("name")?.str()
    }

    /// Returns a reference to the current node's closest sibling
    pub fn next_sibling(&self) -> Result<ADTNodeRef<'a>, AdtError> {
        if self.header.child_count < 1 {
            return self.next_node();
        }

        let mut c = self.first_child()?;

        for _ in 0..self.header.child_count {
            c = c.next_sibling()?;
        }
        Ok(c)
    }

    /// Walks the node's subnodes and searches for one with the specified name
    pub fn subnode_by_name(&self, name: &str) -> Result<ADTNodeRef<'a>, AdtError> {
        let mut c = self.first_child()?;

        for _ in 0..self.header.child_count {
            let prop = c.named_prop("name")?;
            if node_names_equal(prop.str()?, name) {
                return Ok(c);
            }
            c = c.next_sibling()?;
        }
        Err(AdtError::NotFound)
    }

    pub fn is_compatible(&self, compatible: &str) -> Result<bool, AdtError> {
        match self.named_prop("compatible") {
            Ok(prop) => Ok(prop.str_iter().any(|c| c == compatible)),
            Err(AdtError::NotFound) => Ok(false),
            Err(e) => Err(e),
        }
    }

    pub fn compatible(&self, index: usize) -> Option<&str> {
        let prop = self.named_prop("compatible").ok()?;
        prop.str_iter().nth(index)
    }

    pub fn find_carveout_region(&self, paddr: u64, size: u64) -> Result<&'a ADTProperty, AdtError> {
        for prop in self.properties() {
            let prop = prop?;
            if prop.name().starts_with("region-id-") {
                if prop.size != 16 {
                    return Err(AdtError::BadLength);
                }

                if paddr == u64::from_ne_bytes(prop.value[..8].try_into().unwrap())
                    && size == u64::from_ne_bytes(prop.value[8..16].try_into().unwrap())
                {
                    return Ok(prop);
                }
            }
        }
        Err(AdtError::NotFound)
    }

    pub fn carveout_region_num(&self, paddr: u64, size: u64) -> Result<u32, AdtError> {
        let region = self
            .find_carveout_region(paddr, size)?
            .name()
            .strip_prefix("region-id-")
            .ok_or(AdtError::BadValue)?;
        region.parse::<u32>().map_err(|_| AdtError::BadValue)
    }
}

impl<'a> ADTNodeRefMut<'a> {
    pub fn into_properties(self) -> ADTPropertiesIteratorMut<'a> {
        ADTPropertiesIteratorMut {
            remaining: self.header.property_count as usize,
            rest: self.rest,
        }
    }

    pub fn properties(&mut self) -> ADTPropertiesIteratorMut<'_> {
        ADTPropertiesIteratorMut {
            remaining: self.header.property_count as usize,
            rest: self.rest,
        }
    }

    /// Walk the properties at the top of the current node's memory to arrive at
    /// the node immediately following it. This could be a child node or a sibling.
    /// Use the relevant wrappers for additional safety.
    fn next_node(self) -> Result<ADTNodeRefMut<'a>, AdtError> {
        let mut p = self.into_properties();
        while p.next().transpose()?.is_some() {}
        node_from_slice_mut(p.rest)
    }

    /// Walk the properties at the top of the current node's memory to arrive at
    /// the first child node of the current node
    pub fn first_child(self) -> Result<ADTNodeRefMut<'a>, AdtError> {
        if self.header.child_count < 1 {
            return Err(AdtError::NotFound);
        }

        self.next_node()
    }

    /// Searches the node for a property with the given name, and returns it if
    /// found.
    pub fn named_prop(&mut self, name: &str) -> Result<&mut ADTProperty, AdtError> {
        for p in self.properties() {
            let p = p?;
            if p.name() == name {
                return Ok(p);
            }
        }
        Err(AdtError::NotFound)
    }

    pub fn name(&mut self) -> Result<&str, AdtError> {
        self.named_prop("name")?.str()
    }

    /// Returns a reference to the current node's closest sibling
    pub fn next_sibling(self) -> Result<ADTNodeRefMut<'a>, AdtError> {
        if self.header.child_count < 1 {
            return self.next_node();
        }

        let child_count = self.header.child_count;
        let mut c = self.first_child()?;

        for _ in 0..child_count {
            c = c.next_sibling()?;
        }
        Ok(c)
    }

    /// Walks the node's subnodes and searches for one with the specified name
    pub fn subnode_by_name(self, name: &str) -> Result<ADTNodeRefMut<'a>, AdtError> {
        let child_count = self.header.child_count;
        let mut c = self.first_child()?;

        for _ in 0..child_count {
            let prop = c.named_prop("name")?;
            if node_names_equal(prop.str()?, name) {
                return Ok(c);
            }
            c = c.next_sibling()?;
        }
        Err(AdtError::NotFound)
    }

    pub fn is_compatible(&mut self, compatible: &str) -> Result<bool, AdtError> {
        match self.named_prop("compatible") {
            Ok(prop) => Ok(prop.str_iter().any(|c| c == compatible)),
            Err(AdtError::NotFound) => Ok(false),
            Err(e) => Err(e),
        }
    }

    pub fn compatible(&mut self, index: usize) -> Option<&str> {
        let prop = self.named_prop("compatible").ok()?;
        prop.str_iter().nth(index)
    }
}

impl ADTProperty {
    pub fn value_slice(&self) -> &[u8] {
        &self.value
    }

    pub fn value_slice_mut(&mut self) -> &mut [u8] {
        &mut self.value
    }

    pub fn name(&self) -> &str {
        CStr::from_bytes_until_nul(&self.name)
            .unwrap()
            .to_str()
            .unwrap()
    }

    pub fn str(&self) -> Result<&str, AdtError> {
        match CStr::from_bytes_until_nul(&self.value) {
            Ok(cs) => match cs.to_str() {
                Ok(s) => Ok(s),
                Err(_e) => Err(AdtError::BadValue),
            },
            Err(_e) => Err(AdtError::BadValue),
        }
    }

    pub fn str_iter<'a>(&'a self) -> ADTPropertyStringIterator<'a> {
        ADTPropertyStringIterator {
            value: self.value_slice(),
        }
    }

    pub fn set(&mut self, val: &[u8]) -> Result<(), AdtError> {
        if val.len() != self.size as usize {
            return Err(AdtError::BadLength);
        }

        let (value, padding) = self.value_slice_mut().split_at_mut(val.len());
        value.copy_from_slice(val);
        padding.fill(0);
        Ok(())
    }

    pub fn u32(&self) -> Result<u32, AdtError> {
        if self.size != 4 {
            return Err(AdtError::BadLength);
        }

        Ok(u32::from_ne_bytes(self.value[..4].try_into().unwrap()))
    }

    pub fn u64(&self) -> Result<u64, AdtError> {
        if self.size != 8 {
            return Err(AdtError::BadLength);
        }

        Ok(u64::from_ne_bytes(self.value[..8].try_into().unwrap()))
    }

    fn size(&self) -> usize {
        size_of::<[u8; ADT_PROPERTY_NAME_SIZE]>()
            + size_of::<u32>()
            + align(self.size as usize & !ADT_TEMPLATE)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::LazyLock;

    use super::*;

    static ADT: LazyLock<&'static ADT> = LazyLock::new(|| {
        let adt_path = "23G93__MacOS/Firmware/all_flash/DeviceTree.j514map.payload";
        let adt_bytes = std::fs::read(adt_path).unwrap();
        ADT::from_slice(Box::new(adt_bytes).leak()).unwrap()
    });

    #[test]
    fn uart_reg() -> Result<(), AdtError> {
        assert_eq!(
            ADT.node_path_trace("/arm-io/uart0")?.get_reg("reg", 0),
            Ok((0x391200000, 0x4000))
        );
        Ok(())
    }

    #[test]
    fn uart_compat() -> Result<(), AdtError> {
        assert_eq!(
            ADT.node_path("/arm-io/uart0")?.compatible(0),
            Some("uart-1,samsung")
        );
        Ok(())
    }

    #[test]
    fn root_is_compatible() -> Result<(), AdtError> {
        assert!(ADT.root().is_compatible("J514mAP")?);
        assert!(ADT.root().is_compatible("AppleARM")?);
        assert!(!ADT.root().is_compatible("foobar")?);
        Ok(())
    }

    #[test]
    fn get_root() {
        assert_eq!(ADT.node_path("/"), Ok(ADT.root()))
    }

    #[test]
    fn carveout_region() -> Result<(), AdtError> {
        assert_eq!(
            ADT.node_path("/chosen/carveout-memory-map")?
                .carveout_region_num(0x00000108D2EA4000, 0x0000000000004000),
            Err(AdtError::NotFound) // The template ADT does not have the carveouts filled in
        );
        Ok(())
    }

    #[test]
    fn set_prop_roundtrip() -> Result<(), AdtError> {
        let mut adt2_bytes = Box::from(&ADT.0);
        let adt2 = ADT::from_slice_mut(&mut adt2_bytes)?;
        adt2.node_path_mut("/vram")?
            .named_prop("reg")?
            .set([123u64, 456u64].as_bytes())?;
        assert_eq!(
            adt2.node_path_trace("/vram")?.get_reg("reg", 0)?,
            (123u64, 456u64)
        );
        Ok(())
    }
}
