# 体积与内存优化策略

> 日期：2026-12-10
> 背景：S31 只有 16 MB PSRAM + 512 KB SRAM，flash 里内核分区按 annoyedmilk 的布局只有 4 MB。板上 Linux 跑起来后 MemTotal 约 11.2 MiB。StarryOS 的目标是比它更小、更快，所以体积不是"优化项"，是"能不能放得下"的前置条件。

## 一、基线数据（riscv64 QEMU 构建，未做任何优化）

```
   text	   data	    bss	    dec	
38632911	  12912	 417792	39063615
```

| 段 | 大小 | 问题 |
|---|---|---|
| text | **38.6 MB** | 远超 4 MB 的内核分区，必须降一个数量级 |
| data | 12.9 KB | 正常 |
| bss | 417 KB | 可接受，但 S31 上要占 PSRAM |

text 38.6 MB 说明默认 release profile 没有做跨 crate 的死代码消除（没有 LTO），加上大量 feature 把网络栈、文件系统、显示、输入全链进来了。

## 二、目标

| 指标 | Linux 现状 | StarryOS 目标 |
|---|---|---|
| 内核镜像（XIP 放 flash） | — | **≤ 2 MB** |
| 内核运行时占用（PSRAM） | 约 4.2 MB（Image + 保留区） | **≤ 3 MB** |
| 系统可用内存 | 11.2 MiB | **≥ 12 MiB** |
| 启动到 shell | 约 3.5 秒 | 目标更快 |

## 三、编译期瘦身（按收益排序）

### 1. LTO + 单 codegen unit

在根 `Cargo.toml` 加 release profile：

```toml
[profile.release]
lto = "fat"
codegen-units = 1
opt-level = "z"
panic = "abort"
strip = true
```

- `lto = "fat"`：跨 crate 死代码消除，对 38MB 这种规模是数量级的收益
- `opt-level = "z"`：优先体积而非速度，S31 只有 320 MHz，但代码体积换来的 cache 命中率提升通常值得
- `panic = "abort"`：去掉 unwind 表和 panic 格式化的一部分
- `strip = true`：去掉符号

### 2. 关掉不需要的 feature

`kernel/Cargo.toml` 里 axfeat 启用的特性：

```
fp-simd, irq, uspace, page-alloc-4g, alloc-slab,
multitask, task-ext, sched-rr, rtc,
fs-ng-ext4, net-ng
```

按阶段裁剪：

| feature | 建议 | 理由 |
|---|---|---|
| `page-alloc-4g` | **先关** | 32 位地址空间只有 4GiB，这个特性是给 64 位准备的大页分配 |
| `display` / `input` | 关 | S31 没有屏和键鼠 |
| `vsock` | 关 | 虚拟机专用 |
| `rtc` | 可关 | S31 没有 RTC，板上 Linux 也是靠 NTP |
| `net-ng` | 保留 | 阶段三要做网口 |
| `fs-ng-ext4` | 保留 | rootfs |

`starry-kernel` 的 `qemu` feature 里还带着 `axfeat/bus-pci`、`axfeat/display`、`starry-kernel/input`，上板时要换成板级 feature。

### 3. 关 backtrace

启动日志里 `backtrace = true`，会链入符号解析和栈回溯代码。上板版本关掉。

## 四、运行时内存

### 已改

`kernel/src/config/riscv32.rs` 的内核栈从 256 KB 降到 **64 KB**：

```rust
pub const KERNEL_STACK_SIZE: usize = 0x1_0000;  // 原 0x4_0000
```

256 KB 是 riscv64 的默认值，对 16 MB 内存的设备太大。Linux 的内核栈一般是 16 KB，64 KB 留了足够余量。

### 待评估

| 项 | 当前值 | 说明 |
|---|---|---|
| `USER_STACK_SIZE` | 512 KB | busybox 能跑，等实测后考虑降到 256 KB |
| slab 分配器 | 默认 | `alloc-slab` 的缓存粒度在 11 MB 内存下可能偏大，要看运行时 `free` |
| 网络缓冲 | smoltcp 默认 | 任务书项目三修过 `SO_RCVBUF`，默认 64 KB 对 S31 偏大，可按需调小 |
| 日志缓冲 | 默认 | log level 调到 warn 或 error，减少 ring buffer |

## 五、S31 特有的空间账

| 资源 | 大小 | 规划 |
|---|---|---|
| 内部 SRAM | 512 KB | 内核不常驻，只放 DMA 池、trap 代码、共享环；内核主体走 XIP |
| PSRAM | 16 MB | 内核数据段 + 堆 + 用户态；目标留 12 MB 以上给用户 |
| flash 内核分区 | 4 MB | 内核 text 放这里，XIP 执行，不拷到 PSRAM |

和 annoyedmilk 的 Linux 相比，StarryOS 能省的地方：

1. **不需要 OpenSBI 的 192 KB + 无线固件堆 256 KB**（如果不用 Wi-Fi）
2. **不需要 pstore 32 KB**（除非要崩溃日志）
3. **页表更省**：Sv32 两级，每级 4 KB；Linux 用 Sv32 也一样，但 StarryOS 的内核映射可以用 4 MB 大页（superpage），页表项更少
4. **没有 CMA、没有 zram**：省掉压缩内存的开销

## 六、用户空间

- 用 musl 静态链接的 BusyBox 单文件（约 1 MB），代替整套 coreutils
- rootfs 优先 cramfs 或 squashfs（压缩只读），overlay 只放配置
- 测试程序按需编译，不打包开发工具

## 七、度量方法

每轮改动后记录：

```bash
# 段大小
size target/riscv32imafc-unknown-none-elf/release/starryos

# 镜像大小
ls -lh StarryOS_riscv32-qemu-virt.bin

# 运行时内存（QEMU/板上）
free
cat /proc/meminfo
```

这些数字直接进实验记录，最终形成"StarryOS vs Linux"的对比表，就是任务书阶段五要的答辩材料。

## 八、当前已落地

- [x] 内核栈 256 KB → 64 KB
- [ ] release profile：LTO、opt-level=z、panic=abort、strip
- [ ] 关 `page-alloc-4g`、`display`、`input`、`vsock`
- [ ] 关 backtrace
- [ ] 实测 riscv32 的 text 段大小并和 riscv64 对比
