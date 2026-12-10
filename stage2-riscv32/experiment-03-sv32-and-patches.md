# 实验 03：Sv32 页表与逐层补齐

> 日期：2026-12-10
> 目的：补 Sv32 页表适配层，然后沿着编译错误一层层往上修。
> 结果：从页表层一路修到网络层，**只剩 lwext4 一个错误**（缺 riscv32 的 musl C 工具链）。

## 一、改动总览

一共 11 个 crate 打了补丁，全部用 `[patch.crates-io]` 指向 `StarryOS/patches/` 下的本地副本，diff 存档在同目录 `patches/`。

| crate | 改动 | 原因 |
|---|---|---|
| page_table_entry | 新增 `Rv32PTE` | Sv32 的 PTE：PPN 22 位、物理地址 34 位、flags 低 10 位 |
| page_table_multiarch | bits32 加 riscv32 分支；arch/riscv.rs 加 `Sv32MetaData` 和 `Sv32PageTable` | Sv32 每级 1024 项、10+10+12 位；原 bits32 是给 ARMv7 写的（4096 项、12 位索引） |
| axcpu | satp 按位宽选 Sv32/Sv39 | 原代码写死 `Mode::Sv39` |
| axhal | paging.rs 的 `PageTable` 别名拆成 riscv32/riscv64 两条 | 原来 riscv32 也指向 `Sv39PageTable` |
| axio | 加 `#![feature(core_io)]` | nightly-2026-06-01 把 `core::io` 变成 unstable feature |
| axfs_devfs | `AtomicU64` → `AtomicU32` | urandom 的 LCG 种子，32 位够用 |
| axfs-ng-vfs | `AtomicU64` → `AtomicU32` | 设备 ID 计数器 |
| axtask | `AtomicU64` → `AtomicU32` | 任务 ID 计数器 |
| axsync | `AtomicU64` → `AtomicU32` | mutex 的 owner_id |
| axdriver_virtio | 加 riscv32 的 `PCI_IRQ_BASE` | 原来只有 x86_64/riscv64/loongarch64/aarch64 四个分支 |
| axnet | `10 * GB` → `512 MiB` 常量 | 32 位 usize 下 10GB 编译期溢出（E0080） |

## 二、Sv32 的关键实现

### Rv32PTE

```rust
pub struct Rv32PTE(u32);

impl Rv32PTE {
    // bits 10..32 (PPN 22 bits)
    const PHYS_ADDR_MASK: u32 = u32::MAX - ((1 << 10) - 1);
}

impl GenericPTE for Rv32PTE {
    fn new_page(paddr: PhysAddr, mflags: MappingFlags, _is_huge: bool) -> Self {
        let flags = PTEFlags::from(mflags);
        Self(flags.bits() as u32 | ((paddr.as_usize() >> 2) as u32 & Self::PHYS_ADDR_MASK))
    }
    fn paddr(&self) -> PhysAddr {
        PhysAddr::from((((self.0 & Self::PHYS_ADDR_MASK) as u64) << 2) as usize)
    }
    // ...
}
```

和 Rv64PTE 的差别只有位宽：`u64` → `u32`，掩码从 `bits 10..54` 变成 `bits 10..32`。物理地址还原时先转 `u64` 左移再截断，避免 32 位左移溢出。

### bits32 的架构分支

原代码只有 ARMv7 和"其他"两档，加了 riscv32 一档：

```rust
#[cfg(target_arch = "arm")]
const ENTRY_COUNT: usize = 4096;
#[cfg(target_arch = "riscv32")]
const ENTRY_COUNT: usize = 1024;   // Sv32 每级 1024 项
#[cfg(not(any(target_arch = "arm", target_arch = "riscv32")))]
const ENTRY_COUNT: usize = 512;

#[cfg(target_arch = "riscv32")]
const fn p1_index(vaddr: usize) -> usize { (vaddr >> 22) & 0x3FF }
#[cfg(not(target_arch = "riscv32"))]
const fn p1_index(vaddr: usize) -> usize { (vaddr >> 20) & 0xFFF }

#[cfg(target_arch = "riscv32")]
const fn p2_index(vaddr: usize) -> usize { (vaddr >> 12) & 0x3FF }
#[cfg(not(target_arch = "riscv32"))]
const fn p2_index(vaddr: usize) -> usize { (vaddr >> 12) & 0xFF }
```

### Sv32MetaData

```rust
impl<VA: SvVirtAddr> PagingMetaData for Sv32MetaData<VA> {
    const LEVELS: usize = 2;
    const PA_MAX_BITS: usize = 34;
    const VA_MAX_BITS: usize = 32;
    type VirtAddr = VA;
    fn flush_tlb(vaddr: Option<VA>) { <VA as SvVirtAddr>::flush_tlb(vaddr); }
}

pub type Sv32PageTable<H> = PageTable32<Sv32MetaData<VirtAddr>, Rv32PTE, H>;
```

## 三、错误递进过程

每修一层，错误就往上跳一层，说明架构层是在逐步收敛：

```
page_table_multiarch / page_table_entry  →  axhal  →  axio / axfs_devfs / axfs-ng-vfs
  →  axtask  →  axsync  →  axnet  →  lwext4（当前卡点）
```

AtomicU64 在五个 crate 里连环出现（axfs_devfs、axfs-ng-vfs、axtask、axsync，加最初的 axcpu），说明 ArceOS 这套代码的 64 位假设是散落在各层的，不是一个地方能改完。

## 四、剩余错误

只剩 `lwext4_rust v0.2.0`：CMake 工具链文件写死 `riscv32-linux-musl-cc`，找不到编译器。

两条路：

1. 装 riscv32 的 musl 交叉工具链（和现有的 `riscv64-linux-musl-cross` 对应）
2. 阶段二早期不需要 ext4，把相关 feature 关掉，先让核心编过

建议先走 2，减少变量；等 QEMU 跑起来再回来补 ext4。

## 五、下一步

1. 处理 lwext4（关 feature 或装工具链）
2. 编译通过后，改 `make/Makefile` 的 TARGET 分支和 `make/platform.mk` 的 ARCH 分支，接 `make ARCH=riscv32 build`
3. 写 `axplat-riscv32-qemu-virt` 平台包（CLINT、8250 串口、Sv32）
4. **回归验证 riscv64 基线**：所有 patch 都加了条件编译，理论上不影响 64 位，但必须实跑确认
