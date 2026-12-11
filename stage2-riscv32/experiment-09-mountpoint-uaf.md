# 实验 09：挂载点析构 panic 的根因与修复

> 日期：2026-12-11
> 目标：修掉 `cd` 进挂载点后再重定向/执行外部命令触发的内核 panic。
> 结果：**根因是堆分配器拿到两段空闲内存后提前复用活动块，不是 VFS**。
> 修复后真机验收全过。

## 一、现象

```
/ # cd /tmp
/tmp # echo hi > /tmp/x     # 文件有时创建失败，有时成功
/tmp # ls                   # 子进程退出后内核 panic
```

panic 位置不固定：有时在 `Arc<Mountpoint>::drop_slow`
（`fault_vaddr=0x0 (WRITE)`），有时在 `MemoryNode::metadata`
（`fault_vaddr=0x44 (READ)`）。共同点是挂载点对象被清零（dev=0、root=0）。

## 二、二分与观测

用 serial_probe 自动发命令，逐层加临时打点（`info!`）观察
`Arc<Mountpoint>` 的 strong/weak：

1. `chdir /tmp` 后：`mp=0x5040fc08 dev=4 strong=2 weak=1`，正常。
2. fork 的 FsContext 克隆开始时：`dev=0 strong=0 weak=0xffffffff`，
   块已经被清零/复用。
3. 继续细分到 `ProcessData::new`：在 `Scope::new()`（scope-local 的
   `FS_CONTEXT` 默认值）执行后，挂载点块被清零——**新 scope 的分配拿到了
   仍在使用的堆块**。
4. `weak=0xffffffff` 说明 ArcInner 已经被释放并清零，之后又被 clone
   “复活”。

只调整 `ProcessData::new` 的代码布局（多两个局部变量/日志），问题会暂时
消失——典型的堆布局/时序敏感问题，而不是稳定的 VFS 逻辑错误。

## 三、根因

ESP32-S31 上有两段 FREE 内存：

- `[0x5018d000, 0x50200000)`：内核 BSS 与内嵌 rootfs 之间的小段（约 448 KB）
- `[0x503ff000, 0x50e80000)`：主段（约 10.5 MB）

`axruntime` 用最大段初始化 slab 堆，然后对第二段调用
`global_add_memory`。第二段加入后，slab 分配器会把**仍在使用的堆块**
当作空闲块再次发出：新 `Scope` 的分配正好落在 `/tmp` 挂载点的
`ArcInner` 上，初始化时把 strong/weak/dev/root 全部清零。之后：
`cd` 的 Location 持有的是已释放的 Arc → fork 时 clone 复活 → 子进程退出
析构 → panic。

QEMU 只有一段连续内存，所以永远不复现；这也是之前“QEMU 正常、上板才炸”
的原因。

## 四、修复

`patches/axruntime`：只使用最大的空闲段，其余段跳过，并打印

```
skip extra heap region [PA:0x5018d000, PA:0x50200000)
```

代价是少 448 KB 堆（剩余约 10.5 MB），对本阶段没有影响。

## 五、验证

2026-12-11，真机连续执行：

```
cd /tmp
echo hi > /tmp/x
ls
cat /tmp/x        # hi
cd /
uname -a          # Linux starry 10.0.0 10.0.0 riscv32 GNU/Linux
ps                # PID 7 /bin/sh, PID n ps
free
cd /dev; ls; cd /
uname
```

全部正常，RGB 心跳持续，无 panic。

## 六、经验

- 板级移植时“多段空闲内存”不能想当然地全部交给通用分配器；
  先用最大段、跳过其余段更稳。
- 出现“对象被清零/字段是垃圾”的 panic，优先怀疑堆块被提前复用，
  用 strong/weak 计数打点比读代码更快定位。
- QEMU 不复现不等于代码没问题，可能只是内存布局不同。
