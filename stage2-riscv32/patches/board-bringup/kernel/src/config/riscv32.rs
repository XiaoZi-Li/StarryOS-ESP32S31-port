//! Architecture-specific configurations for RISC-V 32-bit (Sv32).

/// The RV32 release build needs more than 68 KiB on the fork path alone.
/// The user-task loop, do_clone and the 1024-entry FD table initializer
/// have overlapping stack frames. Leave room for nested calls and IRQs.
pub const KERNEL_STACK_SIZE: usize = 0x2_0000;

/// The base address of the user space.
pub const USER_SPACE_BASE: usize = 0x1000;
/// The size of the user space (0x1000 .. 0x4000_0000).
pub const USER_SPACE_SIZE: usize = 0x3fff_f000;

/// The highest address of the user stack.
pub const USER_STACK_TOP: usize = 0x4000_0000;
/// The size of the user stack.
pub const USER_STACK_SIZE: usize = 0x8_0000;

/// The lowest address of the user heap.
pub const USER_HEAP_BASE: usize = 0x2000_0000;
/// The size of the user heap.
pub const USER_HEAP_SIZE: usize = 0x1_0000;
/// The maximum size of the user heap (for brk expansion).
pub const USER_HEAP_SIZE_MAX: usize = 0x1000_0000;

/// The base address for user interpreter.
pub const USER_INTERP_BASE: usize = 0x400_0000;

/// The address of signal trampoline (placed at top of user heap).
pub const SIGNAL_TRAMPOLINE: usize = 0x3000_1000;
