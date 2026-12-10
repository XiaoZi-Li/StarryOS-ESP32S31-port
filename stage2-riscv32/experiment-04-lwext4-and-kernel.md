# 实验 04：补齐 lwext4 与网络层，进入内核主体

> 日期：2026-12-10
> 目的：处理 lwext4 的 C 工具链依赖，继续往上修。
> 结果：第三方依赖全部编过，错误进入 StarryOS 自己的 `starry-kernel`（31 个错误）。

## 一、lwext4 的解法

`lwext4_rust` 的 `build.rs` 用 CMake 编译 ext4 的 C 代码，工具链文件写死 `riscv32-linux-musl-cc`，没有 feature 开关。它的依赖链是 `lwext4_rust ← axfs-ng ← axfeat/axruntime/starry-kernel`，关不掉，而且 QEMU 的 rootfs 是 ext4，关掉会影响后续启动用户态。

所以选择装工具链：

```bash
cd ~/starry-esp32s31
mkdir -p toolchains
curl -sL -o toolchains/riscv32-linux-musl-cross.tgz https://musl.cc/riscv32-linux-musl-cross.tgz
cd toolchains && tar xzf riscv32-linux-musl-cross.tgz && rm riscv32-linux-musl-cross.tgz
```

版本：GCC 11.2.1（2021-11），和现有的 riscv64-linux-musl-cross 同一批。`riscv32-linux-musl-gcc` 和 `riscv32-linux-musl-cc` 两个名字都有。

环境脚本已更新：

```bash
export PATH="$HOME/starry-esp32s31/toolchains/riscv32-linux-musl-cross/bin:$HOME/starry-work/toolchains/riscv64-linux-musl-cross/bin:$PATH"
```

## 二、axnet-ng 补丁

lwext4 过了之后，`axnet-ng` 又冒出两个 `AtomicU64`：

| 文件 | 字段 | 用途 |
|---|---|---|
| `src/device/vsock.rs` | `consecutive_idle` | 空闲轮次计数 |
| `src/general.rs` | `send_timeout_nanos` / `recv_timeout_nanos` | SO_SNDTIMEO / SO_RCVTIMEO 的纳秒值 |

改成 `AtomicU32` 后有三处类型转换：

- `Duration::from_nanos(nanos)` → `nanos as u64`（两处）
- store 时 `timeout.as_nanos() as u64` → `.min(u32::MAX as u128) as u32`（钳位，避免超时值截断出错）
- vsock 返回值 `(idle, interval)` → `(idle as u64, interval)`

**注意**：u32 纳秒最大约 4.29 秒，超过的超时设置会被钳到 4.29 秒。对大多数网络超时够用，但这是精度损失，后续可以换成 `portable-atomic` 的 `AtomicU64`（用锁模拟）来消除。

补丁存档：`patches/axnet-ng.patch`。

## 三、当前进展

第三方依赖全部编过了，错误进入 `starry-kernel`（仓库内代码，可直接改），一共 31 个，分四类：

| 类型 | 位置 | 说明 |
|---|---|---|
| `Unsupported architecture` | `kernel/src/config/mod.rs:21` | 内核配置的架构匹配没有 riscv32 分支 |
| `AtomicU64` | `kernel/src/file/event.rs:3` | 事件计数，同前 |
| E0308 类型不匹配 | `kernel/src/syscall/ipc/msg.rs:743-747` | syscall ABI 里 u64/u32 位宽，`msg_msg` 相关常量 |
| E0599 `Sysno::renameat` 不存在 | `kernel/src/syscall/mod.rs:62` | `syscalls-0.8.1` 的 riscv32 架构表里没有 `renameat` 变体，而 riscv64 有 |

第四类值得注意：`syscalls` crate 对 riscv32 的 syscall 编号表和 riscv64 不完全一致（比如 `renameat` 在 riscv32 的表里可能叫别的，或者该 crate 的 riscv32 定义是旧版）。这会导致 syscall 分发层要按架构做适配，是内核主体改造的第一个真实设计问题。

## 四、下一步

1. 给 `kernel/src/config/mod.rs` 加 riscv32 分支（先看它支持的架构配置长什么样）
2. 改 `kernel/src/file/event.rs` 的 `AtomicU64`
3. 处理 `msg.rs` 的 u64/u32 类型（syscall ABI 位宽）
4. 处理 `Sysno::renameat`：查 `syscalls` crate 的 riscv32 表，决定是按架构映射还是补一个兼容层
5. 31 个错误清完后，接 `make ARCH=riscv32` 和平台包
