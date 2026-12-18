# `shell-cassandra-code` 公共 API 文档

本文档梳理 `shell-cassandra-code`（路径：`crates/code`）对外暴露的全部公共 API。重构后所有内部实现模块（`parse`、`scan`、`analysis`、`lang`、`strict`）均为私有，仅在 crate 根部统一导出下述接口；所有返回值的公开函数均带有 `#[must_use]`。

---

## 1. Cargo Features

| Feature | 默认开启 | 说明 |
| --- | :---: | --- |
| `ruby` | 是 | 启用 `tree-sitter-ruby` 解析 Ruby 代码。关闭时 `Language::Ruby` 仍存在，但采取保守降级：`read` 仅返回 `Act::Unread`、`understand` 返回 `NotUnderstood`、`parses` 返回 `false`、`refusal` 返回 `None`。 |
| `perl` | 是 | 启用 `ts-parser-perl` 解析 Perl 代码。关闭时的降级行为同 `ruby`。 |
| `__testing` | 否 | 内部测试专用开关（`#[doc(hidden)]`，不属于 SemVer 承诺范围），开启后暴露 `shell_cassandra_code::testing` 模块。 |

---

## 2. 公开常量

来源：`crate::parse::budget`（在 `lib.rs` 根部重导出）。

| 常量 | 类型与值 | 说明 |
| --- | --- | --- |
| `MAX_DEPTH` | `usize = 8` | 代码嵌套执行代码（如 `exec("…")` 套 `exec("…")`）的最大跟踪深度。 |
| `MAX_TREE_DEPTH` | `usize = 400` | AST 遍历及括号/模板嵌套的最大深度；超出后不继续深入读取，并标记 `Reading::deep = true` 或预扫描拒绝。 |
| `MAX_LEN` | `usize = 65536` (`64 * 1024`) | 允许读取的最大代码字节数（64 KiB）；超过此长度不扫描也不解析，直接视为不可读 / 不理解。 |

---

## 3. 公开类型与方法

### 3.1 `Language`

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Language {
    Python,
    JavaScript,
    Ruby,
    Perl,
}
```

表示待分析代码的源语言：Python（CPython）、JavaScript（Node / Bun / Deno）、Ruby（CRuby，受 `ruby` feature 控制）、Perl 5（受 `perl` feature 控制）。

---

### 3.2 `Arg`

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arg {
    /// 静态完全已知的字面值，如 `'/tmp/x'`、`~/a`。
    Known(String),
    /// 仅在运行时可知的值，保留截断后的源码片段。
    Unknown(String),
    /// 前缀目录已知但后缀动态拼接的路径（如 `'/home/me/.ssh/id_' + name`）。
    Below {
        /// 已知目录前缀（带末尾 `/`）。
        folder: String,
        /// 原始表达式截断文本。
        source: String,
    },
}
```

| 方法签名 | 说明 |
| --- | --- |
| `pub fn known(&self) -> Option<&str>` | 当且仅当为 `Arg::Known(text)` 时返回 `Some(text)`，否则返回 `None`。 |
| `pub fn text(&self) -> &str` | 返回已知文本，或 `Unknown` / `Below` 的源码片段 `source`。 |

---

### 3.3 `Act`

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    // 文件与目录操作
    Remove(Arg),
    Write(Arg),
    Read(Arg),
    ReadTree(Arg),
    Opaque(Arg),
    Move { from: Arg, to: Arg },
    Link { target: Arg, link: Arg },
    Chmod { path: Arg, mode: Arg },
    Chown(Arg),

    // 工作目录切换与作用域
    Chdir(Arg),
    In(Arg, Vec<Act>),

    // 进程与动态代码执行
    Script(Arg),
    Program(Vec<Arg>),
    Code(Language, String),

    // 不可读与外部代码加载
    Unread(String),
    Downloaded(String),
    Loads(String),

    // 进程环境变量影响
    Environment,
    Started(Vec<Act>),
}
```

按类别说明：

- **文件操作**
  - `Remove(Arg)`：删除文件或目录树（等效 `rm -rf PATH`）。
  - `Write(Arg)`：写入、创建或截断文件。
  - `Read(Arg)`：读取单个文件（如 `open`、`readFileSync`、复制源）。
  - `ReadTree(Arg)`：递归读取目录树（如 `TarFile.add`、`shutil.make_archive`）。
  - `Opaque(Arg)`：传给未知调用的路径，或超出展开上限后被折叠保留的路径。
  - `Move { from, to }`：移动 / 重命名路径（等效 `mv FROM TO`）。
  - `Link { target, link }`：创建链接（等效 `ln TARGET LINK`）。
  - `Chmod { path, mode }`：修改权限（数字字面量会规范为八进制字符串）。
  - `Chown(Arg)`：修改属主。
- **工作目录**
  - `Chdir(Arg)`：切换当前进程工作目录，影响后续相对路径判定。
  - `In(Arg, Vec<Act>)`：在子进程 `cwd` 选项指定目录中执行的一组行为。
- **执行与嵌套代码**
  - `Script(Arg)`：交给 Shell 执行的命令行字符串（如 `os.system`、`child_process.exec`）。
  - `Program(Vec<Arg>)`：不经 Shell 直接启动的程序及其参数列表（首元素为程序名）。
  - `Code(Language, String)`：从字面量动态执行的同语言代码（如 `exec("…")`、`eval("…")`）。
- **不可读与外部加载**
  - `Unread(String)`：无法静态跟踪的代码片段（语法错误、超出预算、未知高风险调用等）。
  - `Downloaded(String)`：从网络或远程注册表加载并运行的代码（如 `https:`、`http:`、`npm:`、`jsr:`）。
  - `Loads(String)`：从工作区外部文件加载的代码（如绝对路径、`file:`、`../x.js`）。
- **环境变量**
  - `Environment`：代码修改了当前进程环境变量（如 `os.environ[…] =`、`process.env.X =`）。
  - `Started(Vec<Act>)`：在受控/被修改环境影响下启动的程序或脚本集合。

---

### 3.4 `Reading`

```rust
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Reading {
    /// 按代码顺序提取出的所有确定行为。
    pub acts: Vec<Act>,
    /// 代码嵌套深度是否超出 `MAX_TREE_DEPTH` 而未能完整遍历。
    pub deep: bool,
}
```

---

### 3.5 `Understanding`

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Understanding {
    /// 存在白名单之外的语法/调用/导入，或解析失败、预算耗尽、空语句。
    NotUnderstood,
    /// 代码完全落在严格计算子集内，且全部文件/进程行为已被 `read` 捕获。
    Understood {
        /// 代码是否可能触发模块导入（Python 即使无 `import` 也为 `true`，因未捕获异常可能导入 `traceback`；JavaScript / Ruby / Perl 为 `false`）。
        imports: bool,
    },
}
```

---

### 3.6 `Budget`

```rust
pub struct Budget { /* private fields */ }
```

实现 `Debug`、`Send`（非 `Sync`）。用于在一次调用或一条命令行中对多段代码或多个问题共享解析树缓存（最近 4 棵树）及工作量上限（完全基于计数而非计时，跨平台确定性一致）。一旦超限并耗尽预算，后续所有查询均直接返回保守答案。

| 方法签名 | 说明 |
| --- | --- |
| `pub fn new(len: usize) -> Self` | 按输入总字节数创建预算（大于 `MAX_LEN` 时按 `MAX_LEN` 截断）。 |
| `pub fn is_spent(&self) -> bool` | 预算是否已因触达上限而停止。 |
| `pub fn read(&self, language: Language, code: &str) -> Reading` | 在当前预算内提取代码行为，并对写入环境变量后的启动行为标记 `Act::Started`。 |
| `pub fn understand(&self, language: Language, code: &str) -> Understanding` | 在当前预算内执行严格白名单判定；若预算耗尽则返回 `NotUnderstood`。 |
| `pub fn understand_python2(&self, code: &str) -> Understanding` | 同 `understand`，但按 Python 2 内建模块集合（仅允许 `sys`、`errno`）判定。 |
| `pub fn parses(&self, language: Language, code: &str) -> bool` | 在当前预算内判断代码能否无错完整解析（预算耗尽返回 `false`）。 |

---

## 4. 顶层公开函数

以下函数均为便捷入口；需要共享解析缓存或对多段代码统一限额时，应优先使用 `Budget` 对应方法。

### 4.1 核心分析入口

| 函数签名 | 说明 |
| --- | --- |
| `pub fn read(language: Language, code: &str) -> Reading` | 新建 `Budget::new(code.len())` 并读取代码行为列表。 |
| `pub fn understand(language: Language, code: &str) -> Understanding` | 判断代码是否完全位于严格计算白名单子集内。 |
| `pub fn understand_python2(code: &str) -> Understanding` | 按 Python 2 的内建模块白名单判断是否完全理解代码。 |

### 4.2 解析与拒绝查询

| 函数签名 | 说明 |
| --- | --- |
| `pub fn parses(language: Language, code: &str) -> bool` | 判断代码按目标语言规则预处理后能否无错完整解析。 |
| `pub fn refusal(language: Language, code: &str) -> Option<&'static str>` | 若代码因文法与真实解释器语义差异、扫描器容量上限或非 ASCII 宿主字符分类差异而在解析前被拒，返回可读原因字符串；否则返回 `None`。 |

### 4.3 编码声明与模块说明符判断

| 函数签名 | 说明 |
| --- | --- |
| `pub fn declares_other_encoding(code: &str) -> bool` | 检测 Python 源码前两行是否包含 PEP 263 编码声明，且会导致按字节读取时解码结果与 UTF-8 不同。 |
| `pub fn is_data_url(specifier: &str) -> bool` | 按 URL 预处理规则（忽略前导控制字符/空格及内嵌 `\t`/`\n`/`\r`，忽略 ASCII 大小写）判断模块说明符是否为 `data:` URL。 |
| `pub fn is_foreign_module(specifier: &str) -> bool` | 判断模块说明符是否指向工作区外来源（网络/注册表 `http:`/`https:`/`jsr:`/`npm:`，或工作区外路径 `file:`、绝对路径、`~`、`..`、Windows 盘符路径）。 |

---

## 5. 内部测试模块 `testing`（`#[cfg(feature = "__testing")]`）

> **注意**：该模块标有 `#[doc(hidden)]`，仅供本 crate 集成测试使用，不面向外部调用方，也不受 SemVer 稳定性约束。

### 5.1 类型

- `#[non_exhaustive] pub struct Work`（`Debug, Clone, Copy, PartialEq, Eq`）：记录单个 `Budget` 的工作量统计，包含公开字段 `reports`、`quiet`、`tangled`、`selected`、`walked`、`listed`、`names`、`handed`、`errors`、`depth`、`marks`、`stopped`。

### 5.2 函数

| 函数签名 | 说明 |
| --- | --- |
| `pub fn read(language: Language, code: &str) -> (Reading, Work)` | 执行 `read` 并返回工作量统计。 |
| `pub fn understand(language: Language, code: &str) -> (Understanding, Work)` | 执行 `understand` 并返回工作量统计。 |
| `pub fn parses(language: Language, code: &str) -> (bool, Work)` | 执行 `parses` 并返回工作量统计。 |
| `pub fn stops(language: Language, code: &str) -> (bool, Work)` | 检查解析是否触发预算停止并返回统计。 |
| `pub fn spent(budget: &Budget) -> Work` | 读取已有 `Budget` 当前累计消耗。 |
| `pub fn scan(language: Language, code: &str) -> (usize, usize, usize, usize)` | 返回预扫描统计 `(depth, marks, odd, backticks)`。 |
| `pub fn raw(language: Language, code: &str) -> (usize, usize)` | 返回原始字节扫描统计 `(raw_depth, raw_marks)`。 |
| `pub fn handed(language: Language, code: &str) -> String` | 返回实际交给文法解析器的预处理后源码文本。 |
| `#[cfg(feature = "perl")] pub fn perl_raw(code: &str) -> Option<&'static str>` | 返回 Perl 原始扫描命中的首个扫描器上限名称。 |
| `#[cfg(feature = "ruby")] pub fn ruby_raw(code: &str) -> Option<&'static str>` | 返回 Ruby 原始扫描命中的首个扫描器上限名称。 |

### 5.3 公开的内部阈值常量（24 个 `usize`）

- 预算与解析限额：`MEASURED_LEN`、`REPORT_BYTES`、`REPORT_BASE`、`HANDED_BYTES`、`HANDED_BASE`、`LOGGED_WEIGHT`、`MAX_QUIET`、`QUIET_IN_ALL`、`TANGLE_RATE`、`TANGLE_BASE`、`MAX_SELECTED`、`SELECTED_IN_ALL`、`WALK_BYTES`、`WALK_BASE`、`LISTED_BYTES`、`LISTED_WORD`、`LISTED_BASE`、`NAMES_KEPT`、`PIECE`
- 预扫描阈值：`MAX_STARS_AFTER_OPERATORS`、`MAX_AWAITED_SLASHES`、`MAX_ODD_SPACES`、`MAX_RAW_STARS`、`MAX_RAW_DEPTH`

---

## 6. 工作区内调用情况速览

在当前工作区中，`shell-cassandra-shell` 实际消费了以下公开接口：

- **类型与常量**：`Budget`、`Language`、`Act`、`Arg`、`Understanding`（`../shell/src/unit/split/work.rs`、`../shell/src/inline/mod.rs`、`../shell/src/inline/apply.rs`）；单测中校验 `MAX_DEPTH`、`MAX_TREE_DEPTH`、`MAX_LEN` 与 `read`。
- **预算方法**：`Budget::new`、`Budget::read`、`Budget::understand`、`Budget::understand_python2`（`../shell/src/inline/apply.rs`）。
- **独立函数**：`declares_other_encoding`（`../shell/src/inline/apply.rs`）、`is_data_url`、`is_foreign_module`（`../shell/src/inline/mod.rs`）。

其余公开接口（`parses`、`refusal`、`Budget::is_spent` / `parses`，以及顶层便捷函数 `read` / `understand` / `understand_python2`）目前主要面向外部独立调用方与本 crate 集成测试暴露。
