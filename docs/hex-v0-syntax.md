# Hex V0 语法规范

- 语言版本：V0
- 文档状态：初版设计规范
- 编译器实现语言：Rust
- 配套文档：[Hex V0 关键字词典](hex-v0-keywords.md)
- 配套示例：`examples/v0_device_demo.hex`

本文定义 Hex V0 的源码组织、普通语法、底层语法和两种编译配置。本文只规定语言设计，不要求当前仓库开始实现编译器。

## 1. 核心规则

1. Hex 是一门语言，不拆分为“高级语言”和“汇编语言”两套源码。
2. 顶层采用扁平、配置式声明；普通函数内部采用结构化语句；机器函数内部采用显式基本块。
3. 普通代码和底层代码可以位于同一文件、同一模块和同一程序。
4. `hosted` 与 `bare` 是编译配置，不是两套语法。
5. 普通语法不自动依赖标准库；只使用 `core` 的普通代码可用于裸机。
6. 整个 Hex 永久不提供 `asm`、汇编字符串、外部汇编器或汇编约束兼容层；这不是 V0 的临时限制，后续版本也不会引入。
7. 所有目标机器码由 Hex 后端直接生成。
8. 关键字与语法形态按整体设计规划；版本只决定启用范围，不改变语言结构。
9. 不引入所有权、借用检查或生命周期标注；内存、共享和资源释放由显式调用表达。

## 2. 源码文件与模块

- 文件扩展名：`.hex`。
- 文本编码：UTF-8。
- 一个文件声明一个模块。
- 顶层只能出现模块指令、导入、能力声明和声明，不能出现可执行语句。
- 声明顺序不影响可见性，模块级符号可以前向引用。
- 局部变量必须先声明后使用。

```text
module app
target x86_64

import std.io
require arch.x86_64
```

`require` 表示源码所需能力，不选择编译目标，也不开启额外权限。若编译目标不满足要求，编译失败。

## 2.1 标准库与分层导入

Hex 的库分为四层：

| 层 | 是否需要 `import` | 说明 |
|---|---:|---|
| `core` | 否 | 语言级基础类型和核心能力，默认可用 |
| `std` | 是 | hosted 标准库，必须显式导入 |
| `bare` | 否 | 裸机运行时 profile，不是普通模块 |
| `arch` | 否 | 目标架构能力命名空间 |

`std` 模块必须显式导入：

```text
import std.io
import std.fs
import std.string
```

也可以使用别名：

```text
import std.io as io
```

导入后使用点号路径：

```text
std.io.println("Hello, Hex")
std.fs.read("input.txt")
```

`core` 默认可用，不需要导入：

```text
let value: Option[u64] = none
let result: Result[u64, string] = err("failed")
```

如果未来 `core` 提供更多模块，可以允许显式导入，但基础 prelude 始终隐式可用。

`bare` 不是模块，而是编译 profile。裸机程序不导入 `bare`，而是通过编译参数选择：

```bash
hex build kernel.hex --profile bare --target x86_64-bare
```

裸机源码通常这样写：

```text
module kernel
target x86_64
require arch.x86_64

entry func @_start() -> never {
    loop {}
}
```

`arch` 也不是普通模块，不通过 `import` 引入。架构能力使用 `arch` 命名空间，并通过 `target` 和 `require` 声明：

```text
target x86_64
require arch.x86_64
```

然后可以直接使用：

```text
machine {
    arch.cpu.pause
}
```

Hex 不使用 Rust 风格的 `::` 路径分隔符，统一使用 `.`。V0 不支持 `import std.*` 通配导入。

## 3. 编译配置

概念命令行如下，具体命令行界面不属于本文语法：

```bash
hex build app.hex --profile hosted --target x86_64-linux
hex build kernel.hex --profile bare --target x86_64-bare
```

| 能力 | `hosted` | `bare` |
|---|---:|---:|
| `core` 核心语言 | 可用 | 可用 |
| `std` 标准库 | 可用 | 不可用 |
| 普通结构化语法 | 可用 | 可用 |
| 机器函数和虚拟寄存器 | 可用 | 可用 |
| 普通用户态硬件能力 | 按目标允许 | 按目标允许 |
| 特权硬件操作 | 禁止 | 按目标和 ABI 允许 |
| `phys`、`mmio` | 默认禁止 | 允许 |
| 中断机器函数 | 禁止 | 允许 |
| 自定义启动入口和链接节 | 受限 | 允许 |
| 操作系统文件、网络、线程 | 由 `std` 提供 | 核心语言不提供 |
| 默认输出 | 宿主可执行文件 | 静态无依赖 ELF64 |

最终裸机链接不允许保留未解析的外部符号。`extern` 只声明接口，不代表可以隐式依赖外部运行时。

## 3.1 标准库范围

完整 `std` 不只是低层系统能力，也包括普通应用需要的能力。它大致分为三层：

### 3.1.1 hosted 操作系统能力

这些能力依赖操作系统，只在 `hosted` profile 下完整可用：

| 模块 | 内容 |
|---|---|
| `std.io` | stdin、stdout、stderr、print、println |
| `std.fs` | 文件、目录、路径、元数据 |
| `std.process` | 参数、环境变量、退出码、子进程 |
| `std.time` | 系统时间、单调时间、睡眠、计时 |
| `std.net` | TCP、UDP、地址解析、socket |
| `std.thread` | 线程、join、线程局部存储 |
| `std.sync` | Mutex、RwLock、Condvar、channel |
| `std.ipc` | pipe、共享内存、消息队列、Unix socket |

### 3.1.2 通用数据能力

这些能力主要属于 `core`，但标准库会在其上提供更完整的实现：

| 模块 | 内容 |
|---|---|
| `std.string` | 字符串、编码、查找、分割、拼接 |
| `std.buf` | 字节缓冲区、容量增长、内存回收 |
| `std.collection` | `Vec`、`Map`、`Set`、`Deque`、`Queue` |
| `std.fmt` | 格式化、解析、进制转换 |
| `std.math` | 数学函数、随机数、哈希 |

### 3.1.3 系统与硬件感知能力

这些能力不是所有语言标准库都会默认提供，但对 Hex 的定位很重要：

| 模块 | 内容 |
|---|---|
| `std.alloc` | 全局分配器、Arena、Pool、Bump |
| `std.mem` | 内存布局、对齐、页大小、cache line |
| `std.cpu` | CPU 拓扑、指令集、NUMA、亲和性 |
| `std.cache` | cache line、prefetch、flush、locality |
| `std.perf` | cycle、instruction、cache miss、bench |
| `std.diag` | backtrace、panic hook、trap handler |
| `std.elf` | ELF section、symbol、relocation |

`bare` profile 不使用 `std`。裸机下的对应能力会放在 `bare` 和 `arch` 层，例如：

```text
bare.start
bare.mem
bare.interrupt
bare.mmio
bare.heap
bare.device

arch.cpu
arch.cache
arch.interrupt
arch.mmio
```

## 3.2 最小 std 与完整 std

V0 的“最小 std”优先打通最常用的基础能力：

```text
std.string
std.buf
std.io
std.fs
std.process
std.alloc
std.time
std.net
std.thread
std.sync
```

完整 `std` 则在此基础上继续扩展更复杂的模块，例如：

```text
std.collection
std.fmt
std.math
std.ipc
std.loader
std.build
std.test
std.diag
std.perf
```

这个顺序不代表重要性排序，而是依赖顺序：先有类型、内存、缓冲区和基础 IO，网络、线程和更高级模块才能稳定落地。

### 3.2.1 V0 最小 std 实现状态总览

截至本轮（Step 13 完成），最小 std 各模块的落地情况：

| 模块 | 状态 | 章节 | 测试 |
|---|---|---|---|
| `std.string` | 部分实现（len/byte_at/slice/eq/字面量 concat） | 3.3 | `tests/std_tests.hex` |
| `std.io` | 部分实现（print/println 字面量与变量） | 3.3 | 同上 |
| `std.process` | 部分实现（argc 真实，argv/environ 占位，exit 真实） | 3.4 | 同上 |
| `std.fs` | 部分实现（open/read/write/close/seek，缓冲长度占位） | 3.5 | 同上 |
| `std.alloc` | 部分实现（mmap 系分配 + 底层 mmap/munmap/mremap） | 3.6 | 同上 |
| `std.buf` | 未开始 | — | — |
| `std.time` | 部分实现（now/mono/sleep 全套真实） | 3.7 | 同上 |
| `std.net` | 部分实现（socket 全套 syscall 封装，无高层 API） | 3.8 | 同上 |
| `std.thread` | 部分实现（spawn/join/yield/sleep） | 3.9 | 同上 |
| `std.sync` | 部分实现（mutex/condvar/rwlock/原子操作全套） | 3.9 | 同上 |

验证入口：

- 编译器单元测试：`cargo test`（10 项）
- std 测试套件：`hex test tests/std_tests.hex`（25 项，覆盖全部上述模块）
- 集成回归：`./tests/run_std_tests.sh`（单元 + 套件 + 10 个示例端到端 + bare 冒烟，13 项）
- 综合示例：`examples/std_showcase.hex`（单程序串起全部模块，退出码定位失败阶段）

已知共性限制（详见各节）：

- 运行时字符串拼接、argv/environ 真实字符串、fs 真实缓冲长度均等待堆缓冲区（`std.buf`）。
- 错误统一为裸返回值（负数/0），`std.errno` 与 `Result` 全覆盖待后续。
- 同步原语为朴素实现（自旋锁无回退、condvar 有唤醒丢失窗口），多线程正确性待加固。

### 3.3 V0 已实现的 std.string 子集

V0 中 `string` 按 16 字节视图表示：指针 + 长度。字符串字面量是只读数据，不需要堆。

已实现：

- `string.len(s) -> u64`
- `string.byte_at(s, i) -> u8`
- `string.slice(s, start, end) -> string`：返回原串的视图，不复制数据。
- `string.eq(a, b) -> bool`：运行时逐字节比较，先比长度。
- `string.concat(a, b) -> string`：仅支持两个字符串字面量的编译期拼接；拼接结果仍是字面量，不分配内存。
- `io.print(s)` / `io.println(s)`：支持字面量和字符串变量。

当前限制与计划：

- 运行时字符串拼接（变量与变量、变量与字面量）需要堆分配器，将在 `std.alloc` 落地后提供，届时 `string.concat` 接受任意字符串值。
- 查找、分割、编码转换属于完整 `std.string`，不在 V0 最小集中。
- V0 不检查 `byte_at` 与 `slice` 的下标越界；边界检查与陷阱属于后续统一安全工作。

### 3.4 V0 已实现的 std.process 子集

已实现：

- `std.process.argc() -> u64`：返回命令行参数个数（包含程序名）。
- `std.process.argv(index) -> string`：返回指定索引的命令行参数（占位实现，返回空字符串；真实字符串需要 `std.alloc` 配合 C 字符串长度计算）。
- `std.process.environ(key) -> Option[string]`：环境变量查找（占位实现，返回 `none`）。
- `std.process.exit(code) -> never`：直接退出进程，不返回。

当前限制与计划：

- `argv` 返回真实参数字符串需要堆分配器（用于复制 C 字符串并计算长度），将在 `std.alloc` 落地后提供。
- `environ` 需要遍历环境变量块并比较键名，同样需堆分配器支持。
- 退出码为 `i32`（传给内核的 8 位低字节），V0 中按 `u64` 接受并在 syscall 时截断。

### 3.5 V0 已实现的 std.fs 子集

已实现：

- `std.fs.open(path: string, mode: u64) -> Result[u64, string]`：打开文件，返回文件描述符或错误。当前使用占位长度 4096，真实文件读写需要缓冲区支持（待 Step 9 `std.buf`/`std.alloc`）。
- `std.fs.read(fd: u64, buf: string) -> Result[u64, string]`：读取文件到缓冲区（string 视图作为缓冲区），返回读取字节数。
- `std.fs.write(fd: u64, buf: string) -> Result[u64, string]`：写入缓冲区到文件，返回写入字节数。
- `std.fs.close(fd: u64) -> Result[void, string]`：关闭文件描述符。
- `std.fs.seek(fd: u64, offset: i64, whence: u64) -> Result[u64, string]`：移动文件偏移量，返回新偏移。

当前限制与计划：

- 文件描述符为 `u64` 句柄，直接映射 Linux fd。
- 缓冲区使用 `string` 视图（ptr+len），读写长度当前硬编码为 4096；真实长度需配合 `std.buf` 或 `std.alloc` 实现。
- `open` 的 mode 参数直接传给内核，V0 不做标志位检查。
- `seek` 的 whence 值（SEEK_SET=0, SEEK_CUR=1, SEEK_END=2）直接传给内核。
- 错误类型均为 `string`，V0 不区分错误码；后续可改为 `std.errno` 等专用类型。

### 3.6 V0 已实现的 std.alloc 子集

已实现：

- `std.alloc.alloc(size: u64, align: u64) -> u64`：分配内存，返回指针。使用 `mmap(MAP_ANONYMOUS|MAP_PRIVATE)`，大小按对齐向上取整。失败时返回 0（V0 不抛出异常，后续改为 `Result`）。
- `std.alloc.dealloc(ptr: u64, size: u64, align: u64) -> void`：释放内存，使用 `munmap`。调用者需传入原始大小和对齐，内部会重新对齐。
- `std.alloc.realloc(ptr: u64, old_size: u64, new_size: u64, align: u64) -> u64`：调整内存大小，使用 `mremap(MREMAP_MAYMOVE)`。可能移动内存块，返回新指针。
- `std.alloc.mmap(addr: u64, len: u64, prot: u64, flags: u64, fd: i64, off: u64) -> u64`：直接调用 `mmap`，返回映射地址。
- `std.alloc.munmap(addr: u64, len: u64) -> i32`：直接调用 `munmap`，返回 0 表示成功。
- `std.alloc.mremap(old_addr: u64, old_size: u64, new_size: u64, flags: u64, new_addr: u64) -> u64`：直接调用 `mremap`，返回新地址。

当前限制与计划：

- 所有分配函数当前返回裸指针/错误码，不使用 `Result`；V0 依赖调用者检查返回值（0 表示失败）。后续版本将改为 `Result[T, std.errno]`。
- `alloc`/`dealloc`/`realloc` 内部自动按 `align` 向上取整大小，调用者无需手动对齐。
- `realloc` 使用 `MREMAP_MAYMOVE`，内存块可能移动，旧指针失效。
- 无线程安全保证；多线程分配需配合 `std.sync` 实现。
- 无内存池/arena 机制；大对象直接 mmap，小对象后续由 `std.buf` 或 `std.alloc` 的池化层处理。
- `mmap`/`munmap`/`mremap` 暴露底层参数，供高级用法（如文件映射、共享内存、huge pages）。

### 3.7 V0 已实现的 std.time 子集

已实现：

- `std.time.now() -> u64`：返回当前时间（秒），使用 `clock_gettime(CLOCK_REALTIME)`。
- `std.time.now_ns() -> u64`：返回当前时间（纳秒），使用 `clock_gettime(CLOCK_REALTIME)` 计算 `tv_sec * 1e9 + tv_nsec`。
- `std.time.mono_now() -> u64`：返回单调时钟当前时间（秒），使用 `clock_gettime(CLOCK_MONOTONIC)`。
- `std.time.mono_now_ns() -> u64`：返回单调时钟当前时间（纳秒），使用 `clock_gettime(CLOCK_MONOTONIC)`。
- `std.time.sleep(seconds: u64) -> void`：休眠指定秒数，使用 `nanosleep`。
- `std.time.sleep_ns(nanoseconds: u64) -> void`：休眠指定纳秒数，使用 `nanosleep`。

当前限制与计划：

- 所有时间函数使用 `clock_gettime`/`nanosleep` 直接系统调用，无 libc 依赖。
- `now`/`now_ns` 返回裸 `u64`，不使用 `Result`；V0 依赖调用者检查（失败极少见，通常只在内核不支持时发生）。后续版本将改为 `Result[u64, std.errno]`。
- `sleep`/`sleep_ns` 使用 `nanosleep`，被信号中断时不重试；后续版本将自动重试剩余时间。
- 单调时钟（`CLOCK_MONOTONIC`）不受系统时间调整影响，适合测量间隔；实时时钟（`CLOCK_REALTIME`）受 NTP/手动调整影响。
- 纳秒精度依赖硬件时钟精度，实际分辨率通常为微秒级。
- 后续计划：`std.time.duration` 类型、`std.time.Instant`/`Duration` 高级 API、`std.time.format`/`parse` 支持。

### 3.8 V0 已实现的 std.net 子集

已实现：

- `std.net.socket(domain, type, protocol) -> u64`：创建套接字，返回文件描述符。直接调用 `sys_socket`。
- `std.net.bind(sockfd, addr, addrlen) -> i32`：绑定地址到套接字，直接调用 `sys_bind`。
- `std.net.listen(sockfd, backlog) -> i32`：监听连接，直接调用 `sys_listen`。
- `std.net.accept(sockfd, addr, addrlen) -> u64`：接受连接，返回新套接字 fd，直接调用 `sys_accept`。
- `std.net.connect(sockfd, addr, addrlen) -> i32`：发起连接，直接调用 `sys_connect`。
- `std.net.send(sockfd, buf, len, flags) -> u64`：发送数据，返回发送字节数，直接调用 `sys_send`。
- `std.net.recv(sockfd, buf, len, flags) -> u64`：接收数据，返回接收字节数，直接调用 `sys_recv`。
- `std.net.sendto(sockfd, buf, len, flags, addr, addrlen) -> u64`：发送数据到指定地址（UDP），直接调用 `sys_sendto`。
- `std.net.recvfrom(sockfd, buf, len, flags, addr, addrlen) -> u64`：从指定地址接收数据（UDP），直接调用 `sys_recvfrom`。
- `std.net.close(sockfd) -> i32`：关闭套接字，直接调用 `sys_close`。
- `std.net.setsockopt(sockfd, level, optname, optval, optlen) -> i32`：设置套接字选项，直接调用 `sys_setsockopt`。
- `std.net.getsockopt(sockfd, level, optname, optval, optlen) -> i32`：获取套接字选项，直接调用 `sys_getsockopt`。

当前限制与计划：

- 地址结构（sockaddr_in 等）需要手工在缓冲区构造，V0 不提供高级地址辅助函数；后续 `std.net.addr` 将提供 `ipv4_addr`、`ipv6_addr` 等构造器。
- 所有函数返回裸整数/错误码，不使用 `Result`；V0 依赖调用者检查返回值（负值表示错误）。后续版本将改为 `Result[T, std.errno]`。
- 无异步/非阻塞支持；`send`/`recv` 等为阻塞调用。后续 `std.net.async` 将提供 `poll`/`epoll`/`io_uring` 集成。
- 无 TLS/SSL 支持；后续 `std.net.tls` 将提供。
- IPv6 完全支持（domain=10），但 V0 示例仅演示 IPv4。

### 3.9 V0 已实现的 std.thread / std.sync 子集

**std.thread 已实现：**

- `std.thread.spawn(func, arg) -> u64`：创建线程（`clone` 系统调用，`CLONE_VM|CLONE_FS|CLONE_FILES|CLONE_SIGHAND|CLONE_THREAD|CLONE_SYSVSEM`），返回线程 ID。
- `std.thread.join(tid) -> void`：等待线程结束（`wait4`）。
- `std.thread.detach(tid) -> void`：分离线程（V0 为占位实现）。
- `std.thread.yield_now() -> void`：让出 CPU（`sched_yield`）。
- `std.thread.sleep(duration_ns) -> void`：休眠指定纳秒（`nanosleep`，自动换算秒/纳秒）。

**std.sync 已实现：**

- `std.sync.mutex_new() -> u64`：分配互斥锁（8 字节 futex 字，零初始化）。
- `std.sync.mutex_lock(m)` / `std.sync.mutex_unlock(m)`：加锁/解锁。加锁用 `lock cmpxchg` 自旋（0→1），解锁用 `xchg` 原子存储 + `futex(FUTEX_WAKE)` 唤醒一个等待者。
- `std.sync.condvar_new() -> u64`：分配条件变量（8 字节 futex 字）。
- `std.sync.condvar_wait(cv, m)`：释放互斥锁 → `futex(FUTEX_WAIT)` → 重新加锁。
- `std.sync.condvar_signal(cv)`：`futex(FUTEX_WAKE, 1)` 唤醒一个。
- `std.sync.condvar_broadcast(cv)`：`futex(FUTEX_WAKE, INT_MAX)` 唤醒全部。
- `std.sync.rwlock_new() -> u64`：分配读写锁（16 字节：写者标志 + 读者计数）。
- `std.sync.rwlock_read_lock/unlock(rw)`：读者计数原子增减（`lock add/sub`）。
- `std.sync.rwlock_write_lock/unlock(rw)`：写者用 `lock cmpxchg` 独占。
- `std.sync.atomic_load(ptr, order) -> u64`：普通加载（V0 忽略 order）。
- `std.sync.atomic_store(ptr, val, order)`：`xchg` 原子存储。
- `std.sync.atomic_cas(ptr, expected, desired, order) -> bool`：`lock cmpxchg`，返回是否成功。
- `std.sync.atomic_fetch_add(ptr, val, order) -> u64`：`lock xadd`，返回旧值。
- `std.sync.atomic_fetch_sub(ptr, val, order) -> u64`：取负后 `lock xadd`，返回旧值。

当前限制与计划：

- 互斥锁加锁当前为纯自旋（无 `futex(FUTEX_WAIT)` 回退），高竞争场景会浪费 CPU；后续加入两阶段锁（先自旋后休眠）。
- `atomic_load` 未加 `lock` 前缀（x86 上对齐的 8 字节加载本身原子，V0 可接受）；order 参数 V0 忽略，后续映射到 acquire/release/seq_cst 内存屏障（`mfence`/`lfence`）。
- `thread.spawn` 的新线程栈由 mmap 分配 64KB 且未做退出清理；线程函数返回后的栈回收依赖 join。
- `condvar_wait` 存在唤醒丢失窗口（unlock 与 futex_wait 非原子）；完整实现需要 seq_cst 检查循环，后续版本修正。
- rwlock 无写者优先/公平性保证；读者计数溢出未防护。

## 4. 词法规则

### 4.1 标识符与符号

```ebnf
identifier      = letter | "_" , { letter | digit | "_" } ;
qualified_name  = identifier , { "." , identifier } ;
symbol          = "@" , identifier ;
virtual_reg     = "%" , identifier ;
label           = identifier ;
```

- `@name` 用于声明或直接引用模块级符号。
- `%name` 只能用于机器函数，表示 SSA 虚拟寄存器。
- 普通参数、局部变量和字段不使用 `%`。
- 标识符区分大小写。
- 普通函数体中可以直接写 `add(...)` 调用当前模块函数；需要明确符号引用时写 `@add`。

### 4.2 注释

```text
// 单行注释

/*
   多行注释
*/
```

V0 多行注释不支持嵌套。

### 4.3 数字字面量

```text
42
1_000_000
0x2A
0b101010
0o52
3.14
1.0e-9
```

- 支持十进制、十六进制、二进制和八进制整数。
- 数字中的 `_` 只用于分隔，不影响值。
- 整数优先从上下文推导类型；无上下文时默认为 `i32`。
- 浮点字面量无上下文时默认为 `f64`。
- 字面量超出目标类型范围时编译失败。

### 4.4 字符和字符串

```text
'a'
'\n'
'\u{48}'
"Hello, Hex"
"line 1\nline 2"
```

V0 字符串字面量是 UTF-8 只读数据。`string` 类型由 `hosted` 标准库提供，其堆内存通过显式接口管理，不代表字符串字面量本身需要堆。

### 4.5 换行与分号

- 缩进不表达语义。
- 换行结束当前顶层声明、普通语句、字段声明或机器指令。
- 分号 `;` 可以作为显式结束符，但通常省略。
- `(`、`)` 和 `[`、`]` 内部可以自由换行。
- 行尾反斜杠 `\` 是显式续行符；它把下一行拼接进当前逻辑行。
- 续行符必须位于行尾，后面不能跟注释或其他非空白字符。
- 续行符不进入字符串转义语义；跨行字符串仍需要由普通表达式拼接。
- `{}` 表示声明体、函数体、控制流体或机器函数体。

```text
let a: u64 = 1
let b: u64 = 2;
let c: u64 = add(
    a,
    b
)
```

较长的普通语句优先使用括号分组：

```text
let total: u64 = (
    base_value
    + offset_value
    + extra_value
)
```

括号外需要拆行时使用显式续行符：

```text
let total: u64 = \
    base_value + offset_value + extra_value
```

机器函数中的长指令同样可以使用续行符：

```text
entry:
    br_if %finished, \
        exit(%total), \
        body
```

## 5. 类型语法

### 5.1 基础类型

```text
bool
i8 i16 i32 i64 i128
u8 u16 u32 u64 u128
isize usize
f32 f64
char
void never
```

`void` 只能作为返回类型等无值位置使用。`never` 表示不会正常返回，可用于裸机入口和永久循环函数。

### 5.2 数组、切片和范围

```text
[64]u8
[]u8
0..10
0..=10
```

- `[N]T` 是长度为 `N` 的定长数组。
- `[]T` 是切片视图，包含地址和长度，不拥有所指向的数据。
- `a..b` 不包含 `b`，`a..=b` 包含 `b`。
- 切片索引越界必须被检测并触发受控 `trap`，不能由后端静默忽略。

### 5.3 指针和引用

```text
*T
*const T
*mut T
&T
&mut T
```

- 原始指针可以为 `null`，普通引用不能为 `null`。
- 原始指针解引用属于底层操作，编译器不保证其指向有效内存。
- 普通引用是非拥有型视图；`&T` 表示只读访问，`&mut T` 表示可写访问意图，但不是独占性证明。
- 编译器检查引用的类型和访问方式，不通过生命周期证明目标仍然有效。
- 指针和整数之间只能通过显式转换互转。

```text
let value: u64 = *pointer
let reference: &u64 = &value
let address: *u64 = reference as *u64
let integer: usize = address as usize
```

### 5.4 地址类型

```text
phys[T]
virt[T]
mmio[T]
```

- `phys[T]` 表示物理地址。
- `virt[T]` 表示虚拟地址；普通原始指针默认处于当前虚拟地址空间。
- `mmio[T]` 表示内存映射设备地址。
- 三种地址不能相互隐式转换。
- `phys(integer)`、`virt(integer)` 和 `mmio(integer)` 是显式地址构造，元素类型由上下文确定。
- 地址构造只转换表示，不证明地址有效或设备存在；整数值必须能由目标地址宽度表示。
- MMIO 的读写必须使用 `volatile`；是否还需要 `fence` 由程序和设备协议决定。

```text
func @write_device(address: mmio[u32], value: u32) {
    store volatile address, value, align 4
    fence release
}
```

### 5.5 结构体

```text
type Point {
    x: i64
    y: i64
}

let point: Point = Point {
    x: 10,
    y: 20
}

let x: i64 = point.x
```

字段之间可以使用换行或逗号分隔。

V0 未指定 `repr` 的普通结构体由编译器选择布局。需要固定二进制布局时必须使用：

```text
#[repr(C)]
type Descriptor {
    limit: u16
    base: u64
}

#[packed]
type Header {
    magic: u32
    size: u32
}
```

`packed` 类型字段可能非对齐，访问时必须遵守目标平台的对齐规则。

### 5.6 枚举与内建结果类型

```text
enum Status {
    Ready
    Running
    Failed(code: i32)
}
```

V0 可以使用枚举值和字段，但 `match` 模式匹配留待后续版本。条件判断可使用显式判别操作，具体标准接口由 `core` 规定。

内建泛型构造器：

```text
Option[T]
Result[T, E]
```

它们由 `core` 提供，不属于用户自定义泛型。`Option` 表示可能缺失的值；`Result` 表示成功或失败。

```text
Option[u64]
Result[u64, string]
```

核心值构造器：

```text
none
some(value)
ok(value)
err(value)
```

例如：

```text
let maybe: Option[u64] = some(42)
let empty: Option[u64] = none

let result: Result[u64, string] = ok(1)
let failed: Result[u64, string] = err("not found")
```

这些构造器只负责创建核心值；从中取出值需要使用后续 `core` 提供的显式判别接口，而不是异常或隐式解包。

V0 不开放用户自定义泛型类型和泛型函数。

### 5.7 类型别名

```text
alias Address = usize
alias Buffer = [4096]u8
```

别名不创建新的布局或运算规则。

### 5.8 类型宽度与内存布局

V0 的核心类型宽度如下：

| 类型 | 宽度 | 对齐 |
|---|---:|---:|
| `bool` | 1 | 1 |
| `i8` / `u8` | 1 | 1 |
| `i16` / `u16` | 2 | 2 |
| `i32` / `u32` / `f32` | 4 | 4 |
| `i64` / `u64` / `isize` / `usize` / `f64` | 8 | 8 |
| `i128` / `u128` | 16 | 16 |
| `char` | 4 | 4 |
| `*T` / `&T` / `phys[T]` / `virt[T]` / `mmio[T]` | 8 | 8 |
| `[]T` | 16 | 8 |
| `[N]T` | `N * width(T)` | `align(T)` |
| `string` | 16 | 8 |
| `Option[T]` | `align_to(8 + width(T), max(8, align(T)))` | `max(8, align(T))` |
| `Result[T, E]` | `align_to(8 + max(width(T), width(E)), max(8, align(T), align(E)))` | `max(8, align(T), align(E))` |

规则：

1. `string` 在核心层按指针 + 长度的 16 字节视图表示。
2. `[]T` 同样按指针 + 长度的 16 字节视图表示。
3. `[N]T` 的元素连续排列，不自动插入尾部 padding。
4. 指针、引用和地址类型的宽度都由目标指针宽度决定；x86_64 上为 8 字节。
5. 地址类型不能互相隐式转换，也不能和普通指针隐式转换。
6. `void` 和 `never` 没有值布局，不能作为普通局部变量类型。
7. 用户自定义 `type` 的精确布局在后续结构体实现时定义；`#[repr(C)]` 和 `#[packed]` 用于约束布局。

### 5.9 所有权、生命周期与显式管理

Hex 不引入 Rust 式所有权、借用检查或生命周期标注。这是语言级设计，不是 V0 的临时限制。

规则如下：

1. 类型不拥有资源；引用、指针和切片都是非拥有型视图。
2. 不存在生命周期参数、借用检查器或独占性证明。
3. 不允许隐式构造、析构、`drop`、分配、释放、锁释放或清理调用。
4. 需要资源行为时，必须通过显式函数调用表达，例如 `open`/`close`、`alloc`/`free`、`lock`/`unlock`。
5. 局部变量离开作用域不会自动触发隐藏调用。
6. `&T` 只表示只读访问，`&mut T` 只表示可写访问；两者都不保证目标仍然有效，也不保证没有其他访问者。
7. 数据竞争、悬垂引用和资源泄漏属于程序约束，不属于编译器保证。

示例：

```text
func @use_file(path: string, allocator: *Allocator) -> i32 {
    let file: *File = file_open(path)

    if file == null {
        return -1
    }

    let result = file_read(file)
    file_close(file)

    return result
}
```

`defer` 仍保留为未来显式作用域退出机制的候选语法；即使引入，它也必须是显式登记的调用，而不是析构函数。

## 6. 属性

```ebnf
attribute = "#[" , qualified_name , [ "(" , attribute_arguments , ")" ] , "]" ;
```

属性放在所修饰声明之前：

```text
#[align(64)]
global buffer: [4096]u8 = zero

#[link_name("_start")]
#[section(".boot.text")]
entry func @_start() -> never {
    loop {}
}
```

V0 属性含义见关键字词典。`cache`、`prefetch` 和 `cpu` 属性只影响优化，不改变正确性语义。属性参数必须能在编译期求值。

## 7. 顶层声明

### 7.1 常量

```text
const PAGE_SIZE: usize = 4096
const BUFFER_SIZE: usize = 64 * 1024
```

常量 initializer 必须能在编译期求值。

### 7.2 全局对象

```text
global ticks: u64 = 0

#[align(64)]
global rx_buffer: [4096]u8 = zero

global scratch: [4096]u8 = undefined
```

- 普通全局对象必须有确定 initializer，或使用 `zero`。
- `undefined` 只允许用于 `bare` 底层存储，读取尚未初始化的值无效。
- 零初始化存储由裸机启动代码或加载器按 ABI 处理。
- 全局对象具有固定地址，其地址可用于 `offset`、`load` 和 `store`。

### 7.3 外部声明

```text
extern func @boot_info() -> *BootInfo
```

外部声明没有函数体。最终可执行文件若仍包含无法解析的外部符号，链接失败。

## 8. 普通函数

### 8.1 声明

```text
func @add(a: i64, b: i64) -> i64 {
    return a + b
}

func @log_event(message: string) {
    // 省略返回类型等价于 -> void
}
```

- 普通参数使用局部名字，不使用 `%`。
- 普通函数使用 `return`。
- 省略返回类型表示 `void`。
- `return` 表达式必须与声明返回类型一致。
- `never` 函数不能执行普通 `return`。

### 8.2 局部变量

```text
let count: u64 = 0
let inferred = 42
let text: string = "hello"
```

V0 普通 `let` 必须初始化。局部变量声明后默认可以重新赋值：

```text
count = count + 1
```

`mut` 用于引用和指针的可变性，不用于声明局部变量是否可重新赋值。

### 8.3 条件

```text
if count == 0 {
    return 0
} else if count == 1 {
    return 1
} else {
    return count
}
```

条件必须是 `bool`，整数和指针不能隐式转换为布尔值。

### 8.4 循环

```text
for value in values {
    total = total + value
}

for index in 0..10 {
    total = total + index
}

while total < 100 {
    total = total + 1
}

loop {
    if done {
        break
    }
    continue
}
```

`break` 和 `continue` 只能出现在循环内。

### 8.5 显式机器函数调用

普通函数可以直接调用普通函数：

```text
let result = add(1, 2)
```

调用机器函数时使用 `call`，使边界清晰可见：

```text
let status = call @read_status(device_address)
```

## 9. 表达式与运算符

### 9.1 运算符

| 类别 | 运算符 |
|---|---|
| 算术 | `+` `-` `*` `/` `%` |
| 位运算 | `&` `|` `^` `~` `<<` `>>` |
| 比较 | `==` `!=` `<` `<=` `>` `>=` |
| 逻辑 | `and` `or` `not` |
| 赋值 | `=` `+=` `-=` `*=` `/=` `%=` `&=` `|=` `^=` `<<=` `>>=` |
| 范围 | `..` `..=` |
| 转换 | `as` |
| 成员与索引 | `.` `[]` |

`and` 和 `or` 具有短路语义。`not` 用于布尔逻辑非，`~` 用于整数按位取反。

### 9.2 优先级

从低到高排列：

| 优先级 | 形式 |
|---:|---|
| 1 | `or` |
| 2 | `and` |
| 3 | `==` `!=` |
| 4 | `<` `<=` `>` `>=` |
| 5 | `|` |
| 6 | `^` |
| 7 | `&` |
| 8 | `<<` `>>` |
| 9 | `+` `-` |
| 10 | `*` `/` `%` |
| 11 | 一元 `-` `not` `~`、解引用 `*`、取地址 `&` |
| 12 | `as` |
| 13 | 调用、字段、索引和切片 |

赋值是语句，不是可嵌套表达式。范围语法只用于支持范围的上下文，不参与普通算术优先级。

### 9.3 运算行为

- 普通有符号整数加法、减法和乘法溢出时触发受控 `trap`。
- 无符号整数普通运算按对应位宽回绕。
- 除零、无效余数运算和非法移位触发受控 `trap`。
- 机器函数中的 `add`、`sub`、`mul` 和 `neg` 明确按二进制补码回绕。
- 需要底层回绕行为时使用机器函数，不依赖普通表达式的优化结果。

## 10. 普通函数中的显式内存操作

以下写法同时适用于普通函数和机器函数，但操作数形式不同：

```text
let status: u32 = load volatile device_address, align 4
store volatile device_address, value, align 4

let shared: u32 = load atomic acquire atomic_address, align 4
store atomic release atomic_address, new_value, align 4

fence acquire
fence release
fence seq_cst

prefetch future_address, read, locality 0
```

规则：

1. `load` 是表达式，`store`、`fence` 和 `prefetch` 是语句。
2. `volatile` 和 `atomic` 在 V0 不能同时修饰同一次访问。
3. 非原子访问与同地址原子访问并发竞争属于程序错误。
4. `align N` 中的 `N` 必须是 2 的幂，并与访问类型兼容。
5. 省略 `align` 时使用类型的自然对齐。
6. `prefetch` 可以求值为空操作，但不能改变程序结果。

## 11. 普通函数中的机器块

机器块用于少量无返回值的硬件控制：

```text
func @pause_cpu() {
    machine {
        arch.cpu.pause
    }
}

func @disable_interrupts() {
    machine {
        arch.interrupt.disable
    }
}
```

V0 机器块只允许：

- `arch` 硬件能力操作。
- `fence`。
- 不跨越块边界的简单缓存提示。

V0 机器块不允许：

- 声明 `%` 虚拟寄存器。
- 使用 `br`、`br_if`、`ret`。
- 定义或跳转基本块。
- 直接返回普通函数值。
- 嵌入任何目标汇编文本。

需要值数据流或复杂控制流时，必须定义 `machine func`，再通过 `call` 调用。

## 12. 机器函数

### 12.1 基本结构

```text
machine func @sum_words(
    %base: *u64,
    %count: u64
) -> u64 cc(hex_bare) {
entry:
    %zero: u64 = const 0
    br loop(%zero, %zero)

loop(%index: u64, %total: u64):
    %finished: bool = ge %index, %count
    br_if %finished, exit(%total), body

body:
    %address: *u64 = offset %base, %index, scale 8
    %value: u64 = load %address, align 8
    %next_total: u64 = add %total, %value
    %next_index: u64 = add %index, 1
    br loop(%next_index, %next_total)

exit(%result: u64):
    ret %result
}
```

机器函数采用 SSA：

- 每个 `%name` 只能定义一次。
- 值必须在使用前定义。
- 循环和汇合通过基本块参数传递。
- 每个基本块必须以 `br`、`br_if`、`ret`、`trap` 或 `unreachable` 结束。
- 第一个基本块是入口块，不能拥有基本块参数。
- 跳转实参的数量和类型必须与目标块参数一致。
- 省略 `cc(...)` 时使用当前编译配置的默认 Hex ABI。

### 12.2 指令形式

```ebnf
machine_instruction =
      virtual_reg , ":" , type , "=" , machine_operation
    | machine_operation ;
```

常量、算术和比较：

```text
%zero: u64 = const 0
%one: u64 = const 1
%next: u64 = add %zero, %one
%mask: u64 = xor %next, %one
%ready: bool = eq %next, %one
%selected: u64 = select %ready, %next, %zero
%converted: u32 = cast %next, u32
```

地址和内存：

```text
%address: *u64 = offset %base, %index, scale 8
%value: u64 = load %address, align 8
store %address, %value, align 8

%status: u32 = load volatile %device, align 4
store volatile %device, %status, align 4

%shared: u64 = load atomic acquire %atomic_address, align 8
store atomic release %atomic_address, %shared, align 8
```

控制流和调用：

```text
br target(%value)
br_if %condition, if_true(%value), if_false

%result: u64 = call @function(%argument)
call @function_without_result(%argument)
ret %result
ret
trap
unreachable
```

缓存和屏障：

```text
fence acquire
prefetch %future_address, read, locality 0
```

### 12.3 硬件能力操作

```text
machine func @save_state() -> u64 {
entry:
    %state: u64 = arch.interrupt.save
    ret %state
}

machine func @restore_state(%state: u64) {
entry:
    arch.interrupt.restore %state
    ret
}

machine func @idle_once() {
entry:
    arch.cpu.pause
    arch.cpu.halt
    ret
}
```

硬件操作具有固定签名、权限和优化约束。目标不支持操作时编译失败，不允许退化为外部汇编文本。

### 12.4 中断机器函数

```text
interrupt machine func @timer(%frame: *InterruptFrame) -> void cc(interrupt) {
entry:
    // 中断处理
    ret
}
```

- `interrupt machine func` 只能在 `bare` 中使用。
- 参数布局、保存寄存器和栈格式由 `cc(interrupt)` 与目标 ABI 决定。
- `ret` 按中断返回语义 lowering，而不是普通函数返回。
- `InterruptFrame` 的布局必须与目标 ABI 一致。

## 13. 程序入口

### 13.1 `hosted` 入口

```text
module app
target x86_64

import std.io

entry func @main(args: []string) -> i32 {
    io.println("Hello from Hex")
    return 0
}
```

普通可执行程序必须恰好有一个 `entry func`。启动栈、参数准备和进程退出由 Hex `hosted` 启动运行时处理。

### 13.2 `bare` 入口

```text
#[link_name("_start")]
#[section(".boot.text")]
entry func @_start() -> never {
    machine {
        arch.interrupt.disable
    }

    loop {
        machine {
            arch.cpu.halt
        }
    }
}
```

裸机入口的入口寄存器、栈、启动信息和内存布局由 Hex Bare ABI 另行规定。入口不返回操作系统，因为裸机环境不存在宿主进程。

## 13.3 测试函数

```text
module tests
target x86_64

func @add(a: u64, b: u64) -> u64 {
    return a + b
}

test func @add_works() -> bool {
    return add(1, 2) == 3
}

test func @sub_works() -> bool {
    return add(5, 3) - 3 == 5
}
```

`test func` 用于声明测试函数。测试函数通常没有参数，并返回 `bool`。

`hex test file.hex` 会：

1. 编译所有 `test func`。
2. 生成一个临时测试入口。
3. 依次调用每个测试函数。
4. 全部通过时退出码为 `0`。
5. 任意测试失败时退出码非 `0`。

`hex ir file.hex` 会打印 lowering 后的 Hex MIR，用于检查控制流、指令序列和全局布局。

## 14. V0 混合示例

以下示例与 `examples/v0_device_demo.hex` 保持一致：

```hex
// Hex V0 示例：普通业务逻辑与底层设备控制混合。
// 该示例按当前 V0 设计书写，用于展示语法形态，不代表已有编译器实现。

module v0_device_demo
target x86_64
require arch.x86_64

const STATUS_READY: u32 = 1
const COMMAND_START: u32 = 1
const RX_WINDOW: usize = 64

#[align(64)]
global rx_buffer: [4096]u8 = zero

type DeviceState {
    received: usize
    ready: bool
}

func @count_nonzero(bytes: []u8) -> usize {
    let count: usize = 0

    for byte in bytes {
        if byte != 0 {
            count = count + 1
        }
    }

    return count
}

machine func @read_status(%address: mmio[u32]) -> u32 cc(hex_bare) {
entry:
    %status: u32 = load volatile %address, align 4
    fence acquire
    ret %status
}

machine func @write_command(%address: mmio[u32], %command: u32) cc(hex_bare) {
entry:
    fence release
    store volatile %address, %command, align 4
    ret
}

func @sample_device(address: mmio[u32]) -> DeviceState {
    call @write_command(address, COMMAND_START)

    let status = call @read_status(address)

    if status != STATUS_READY {
        return DeviceState {
            received: 0,
            ready: false
        }
    }

    let window: []u8 = rx_buffer[0..RX_WINDOW]

    return DeviceState {
        received: count_nonzero(window),
        ready: true
    }
}

#[link_name("_start")]
entry func @_start() -> never {
    machine {
        arch.interrupt.disable
    }

    loop {
        let state = sample_device(mmio(0xFEB00000))

        if state.ready {
            machine {
                arch.cpu.pause
            }
        }
    }
}
```

该示例只使用 `core` 和底层能力，可在 `bare` 下编译。`count_nonzero` 不依赖裸机，也可以被 `hosted` 程序复用；包含 MMIO 和中断控制的整个模块不能在 `hosted` 下编译。

## 15. 简化 EBNF 总表

以下 EBNF 省略换行细节；声明和语句的结束规则见第 4.5 节。

```ebnf
program =
    module_decl ,
    { target_decl | require_decl | import_decl | declaration } ;

module_decl       = "module" , qualified_name ;
target_decl       = "target" , identifier ;
require_decl      = "require" , qualified_name ;
import_decl       = "import" , qualified_name ;

declaration       = { attribute } , [ "export" ] ,
                    ( const_decl
                    | global_decl
                    | type_decl
                    | enum_decl
                    | alias_decl
                    | function_decl
                    | machine_function_decl
                    | extern_function_decl ) ;

const_decl        = "const" , identifier , ":" , type , "=" , expression ;
global_decl       = "global" , identifier , ":" , type ,
                    [ "=" , ( expression | "zero" | "undefined" ) ] ;

type_decl         = "type" , identifier , "{" , { field_decl } , "}" ;
field_decl        = identifier , ":" , type , [ "," ] ;

enum_decl         = "enum" , identifier , "{" , { enum_variant } , "}" ;
enum_variant      = identifier , [ "(" , [ field_list ] , ")" ] , [ "," ] ;
field_list        = field_decl , { field_decl } ;

alias_decl        = "alias" , identifier , "=" , type ;

function_decl     = [ "entry" ] , "func" , symbol ,
                    "(" , [ parameters ] , ")" ,
                    [ "->" , type ] , block ;

machine_function_decl =
                    [ "interrupt" ] , "machine" , "func" , symbol ,
                    "(" , [ machine_parameters ] , ")" ,
                    [ "->" , type ] ,
                    [ "cc" , "(" , identifier , ")" ] ,
                    "{" , { machine_block } , "}" ;

extern_function_decl =
                    "extern" , "func" , symbol ,
                    "(" , [ parameters ] , ")" , [ "->" , type ] ,
                    [ "cc" , "(" , identifier , ")" ] ;

parameters        = parameter , { "," , parameter } ;
parameter         = identifier , ":" , type ;

machine_parameters = machine_parameter , { "," , machine_parameter } ;
machine_parameter  = virtual_reg , ":" , type ;

block             = "{" , { statement } , "}" ;

statement         = let_stmt
                  | assignment_stmt
                  | if_stmt
                  | for_stmt
                  | while_stmt
                  | loop_stmt
                  | return_stmt
                  | break_stmt
                  | continue_stmt
                  | store_stmt
                  | fence_stmt
                  | prefetch_stmt
                  | machine_block_stmt
                  | expression_stmt ;

let_stmt          = "let" , identifier , [ ":" , type ] , "=" , expression ;
assignment_stmt   = assign_target , assignment_operator , expression ;
if_stmt           = "if" , expression , block ,
                    [ "else" , ( if_stmt | block ) ] ;
for_stmt          = "for" , identifier , "in" , expression , block ;
while_stmt        = "while" , expression , block ;
loop_stmt         = "loop" , block ;
return_stmt       = "return" , [ expression ] ;
break_stmt        = "break" ;
continue_stmt     = "continue" ;

machine_block_stmt = "machine" , "{" , { simple_machine_statement } , "}" ;

machine_block      = label , [ "(" , machine_parameters , ")" ] , ":" ,
                     { machine_instruction } ;

machine_instruction =
                    virtual_reg , ":" , type , "=" , machine_operation
                  | machine_operation ;

type               = primitive_type
                   | array_type
                   | slice_type
                   | pointer_type
                   | reference_type
                   | address_type
                   | named_type
                   | generic_builtin_type ;

array_type         = "[" , integer_literal , "]" , type ;
slice_type         = "[" , "]" , type ;
pointer_type       = "*" , [ "const" | "mut" ] , type ;
reference_type     = "&" , [ "mut" ] , type ;
address_type       = ( "phys" | "virt" | "mmio" ) , "[" , type , "]" ;
generic_builtin_type = ( "Option" | "Result" ) , "[" , type_list , "]" ;

symbol             = "@" , identifier ;
virtual_reg        = "%" , identifier ;
```

EBNF 中的 `expression`、`machine_operation` 和属性参数由前述对应章节扩展，不表示可以接受任意未定义 token。

## 16. V0 合法性检查

编译器至少要执行以下语言级检查：

1. 模块、符号、类型和变量解析。
2. 普通类型、地址类型和机器值类型检查。
3. 普通函数与机器函数的返回规则检查。
4. SSA 单赋值、定义先于使用和基本块参数检查。
5. 基本块终结指令检查。
6. 内存对齐、原子顺序和 `volatile` 规则检查。
7. `hosted`、`bare` 与硬件权限检查。
8. `std` 引用在 `bare` 下的拒绝。
9. 目标架构对 `arch` 操作的支持检查。
10. 裸机最终 ELF 的未解析符号检查。
11. 缓存优化不得改变可观察结果。

## 17. 永久排除与 V0 暂缓内容

### 17.1 整个 Hex 永久排除

以下内容不属于 Hex 的语言设计，任何 Hex 版本都不会引入：

- `asm` 和任何汇编字符串或汇编模板。
- 外部汇编器兼容和目标汇编转义。
- 将未知操作交给外部汇编器的机制。
- 以汇编兼容性为目标的指令命名或操作数规则。
- Rust 源码兼容。
- Rust ABI 兼容。
- Rust 标准库兼容。
- Cargo 生态兼容。

### 17.2 V0 暂缓内容

以下能力不在 V0 中提供，但属于后续版本可扩展范围：

- 用户自定义泛型、trait、impl、闭包、异步和宏。
- `match` 的完整模式匹配。
- 多返回值的机器指令。
- 手工物理寄存器绑定。
- 动态链接。
- 隐式裸机堆分配器。
- 将高级标准库自动模拟到裸机环境的机制。

Hex 的底层能力来自正式机器指令、机器函数、地址类型、硬件能力和 ABI。编译器后续使用 Rust 实现这些规范，不需要引入外部汇编或 LLVM 兼容层。
