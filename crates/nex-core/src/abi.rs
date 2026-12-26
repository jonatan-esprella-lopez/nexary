#![forbid(unsafe_code)]

//! Stable C ABI v1 POD structs & generational opaque handle table (NX-017).
//! Matches `spec/abi/nexary_abi.h`.

pub const ABI_VERSION_MAJOR: u32 = 1;
pub const ABI_VERSION_MINOR: u32 = 0;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NexStatus {
    Ok = 0,
    InvalidArg = 1,
    PermissionDenied = 2,
    Unsupported = 3,
    Unavailable = 4,
    Cancelled = 5,
    Timeout = 6,
    IoError = 7,
    AbiMismatch = 8,
    InternalError = 99,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NexAbiVersion {
    pub major: u32,
    pub minor: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NexHandle {
    pub id: u64,
    pub kind: u32,
    pub generation: u32,
}

pub const fn abi_version() -> NexAbiVersion {
    NexAbiVersion {
        major: ABI_VERSION_MAJOR,
        minor: ABI_VERSION_MINOR,
    }
}

#[allow(clippy::absurd_extreme_comparisons)]
pub fn check_abi_compatible(caller: NexAbiVersion) -> NexStatus {
    if caller.major == ABI_VERSION_MAJOR && caller.minor <= ABI_VERSION_MINOR {
        NexStatus::Ok
    } else {
        NexStatus::AbiMismatch
    }
}

/// Safe generational opaque handle registry preventing UAF and double-close across FFI.
#[derive(Debug, Default)]
pub struct HandleTable<T> {
    slots: Vec<Slot<T>>,
}

#[derive(Debug)]
struct Slot<T> {
    generation: u32,
    kind: u32,
    value: Option<T>,
}

impl<T> HandleTable<T> {
    pub fn new() -> Self {
        Self { slots: Vec::new() }
    }

    pub fn insert(&mut self, kind: u32, value: T) -> NexHandle {
        for (idx, slot) in self.slots.iter_mut().enumerate() {
            if slot.value.is_none() {
                slot.generation = slot.generation.wrapping_add(1).max(1);
                slot.kind = kind;
                slot.value = Some(value);
                return NexHandle {
                    id: (idx as u64) + 1,
                    kind,
                    generation: slot.generation,
                };
            }
        }
        let id = (self.slots.len() as u64) + 1;
        self.slots.push(Slot {
            generation: 1,
            kind,
            value: Some(value),
        });
        NexHandle {
            id,
            kind,
            generation: 1,
        }
    }

    pub fn get(&self, handle: NexHandle) -> Option<&T> {
        let idx = handle.id.checked_sub(1)? as usize;
        let slot = self.slots.get(idx)?;
        if slot.generation == handle.generation && slot.kind == handle.kind {
            slot.value.as_ref()
        } else {
            None
        }
    }

    /// Safe against double-close: second close returns `NexStatus::InvalidArg`.
    pub fn close(&mut self, handle: NexHandle) -> NexStatus {
        let Some(idx) = handle.id.checked_sub(1).map(|i| i as usize) else {
            return NexStatus::InvalidArg;
        };
        let Some(slot) = self.slots.get_mut(idx) else {
            return NexStatus::InvalidArg;
        };
        if slot.generation == handle.generation && slot.kind == handle.kind && slot.value.is_some()
        {
            slot.value = None;
            NexStatus::Ok
        } else {
            NexStatus::InvalidArg
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handle_roundtrip_and_double_close_protection() {
        let mut table = HandleTable::new();
        let h = table.insert(7, "payload-utf8-\0-bytes".to_string());
        assert_eq!(
            table.get(h).map(|s| s.as_str()),
            Some("payload-utf8-\0-bytes")
        );
        assert_eq!(table.close(h), NexStatus::Ok);
        assert!(table.get(h).is_none());
        // Double close must fail cleanly without panic/UB
        assert_eq!(table.close(h), NexStatus::InvalidArg);

        // Reused slot increments generation so stale handle remains invalid
        let h2 = table.insert(7, "new".to_string());
        assert_eq!(h2.id, h.id);
        assert_ne!(h2.generation, h.generation);
        assert!(table.get(h).is_none());
        assert_eq!(table.get(h2).map(|s| s.as_str()), Some("new"));
    }

    #[test]
    fn abi_version_negotiation() {
        assert_eq!(
            check_abi_compatible(NexAbiVersion { major: 1, minor: 0 }),
            NexStatus::Ok
        );
        assert_eq!(
            check_abi_compatible(NexAbiVersion { major: 2, minor: 0 }),
            NexStatus::AbiMismatch
        );
    }
}
