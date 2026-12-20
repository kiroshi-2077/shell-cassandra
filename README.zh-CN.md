# Shell Cassandra

[English](README.md) · [CLI](docs/cli.md) · [报告结构](docs/design/shell-operations.md) · [参与开发](CONTRIBUTING.md)

Shell Cassandra 是一款命令行工具，也提供 Rust 库。它通过静态分析预测一条 Shell 命令可能读取或修改哪些文件，不执行命令，也不连接远程主机。

## 用 `--human` 在终端预览文件操作

**每行一个操作。** 例如，下面这条 SSH 命令会把 `status.txt` 写到哪台机器上？

```sh
shell-cassandra analyze --human --shell posix --cwd /work \
  --command "ssh build 'cat /srv/status' > status.txt"
```

```text
WRITE   local  /work/status.txt
READ    ssh://build  /srv/status
```

重定向符 `>` 在远程命令的引号外。看 `WRITE` 行就能确认，文件写在本地的 `/work/status.txt`，只有 `READ` 发生在远程主机 `build` 上。

`--human` 还会提示已知的分析缺口，并标出不确定的操作。脚本集成请使用默认的 JSON 输出。

## 快速开始：Shell Cassandra CLI

### 预构建二进制

带 tag 的 alpha 预览会在 [Releases 页面](https://github.com/kiroshi-2077/shell-cassandra/releases) 发布 macOS arm64、Linux x86_64 和 Windows x86_64 预构建压缩包，并附带 `SHA256SUMS`。解压前请校验下载文件。[v0.1.0-alpha.2 发布说明](docs/releases/v0.1.0-alpha.2.md) 列出了资产名称、校验命令和平台状态。这些压缩包是面向受信任输入的预览构建，未使用发布者证书签名。

### 从源码构建

准备好 [rustup](https://rustup.rs/) 和编译 tree-sitter 语法所需的 C 编译器。仓库固定使用 Rust 1.99.1。在仓库根目录用 POSIX Shell 构建 release 二进制并分析一条命令：

```sh
cargo build --release --locked -p shell-cassandra-cli
./target/release/shell-cassandra analyze --human --shell posix --cwd /work \
  --command 'cat input.txt > output.txt'
```

```text
READ    /work/input.txt
WRITE   /work/output.txt
```

单引号内的命令作为一个字面参数传给 Shell Cassandra，外层 Shell 不会展开。stdin 示例同样使用带引号的 `printf` 字面量：

```sh
printf '%s' 'cat input.txt > output.txt' | \
  ./target/release/shell-cassandra analyze --shell posix --cwd /work --stdin
```

上面的 stdin 示例省略了 `--human`，默认输出精简 JSON（协议 v2）。用 `--verbose` 获取与 alpha.1 兼容的完整 JSON（协议 v1）。两种 JSON 都能加 `--pretty` 缩进。选项、字段说明和[完整示例](docs/cli.md#complete-examples)见 [CLI 协议](docs/cli.md)。命令文本以 `-` 开头时必须使用 `--command=-TEXT` 这种紧贴写法；由其他程序调用时，直接传入参数数组。其他方言是 `--shell powershell` 和 `--shell cmd`。

退出码 0 表示报告、`--help` 或 `--version`，2 表示用法或输入校验错误，1 表示运行时、I/O、编码或转换失败。覆盖度不影响退出码：`complete`、`partial` 和 `opaque` 都退出 0，读取 stdout 前请先检查退出状态。诊断写到 stderr，不包含调用方提供的值。输入和报告仍可能包含命令、操作数、表达式、主机名和嵌套脚本中的敏感信息；敏感输入请优先走 stdin，避免进入 argv。

CLI 只使用内置分析器，不加载 YAML 规则。YAML 规则仅在库内可用：把 `shell-cassandra-ops-yaml` 注册表传给 `shell-cassandra-shell` 的 `analyze_ops_with`。CLI 包版本 0.1.0-alpha.2 与 JSON 的 `schema_version` 相互独立。CLI 目前是 alpha 开发者预览版，平台状态与资源限制见 [CLI 发布说明](docs/cli-release-notes.md)，引擎行为限制见[已知限制](docs/design/shell-operations.md#limitations)。

## 在 Rust 中使用

当前通过源码接入，API 仍可能变化。如果应用目录与 `shell-cassandra` 并列，在应用的 `Cargo.toml` 中加入以下依赖。目录名不同时请按实际路径调整。

```toml
[dependencies]
shell-cassandra-shell = { path = "../shell-cassandra/crates/shell" }
```

```rust
use shell_cassandra_shell::{analyze_ops, Coverage, OpKind, Paths, Shell, TargetPath};

fn main() {
    let paths = Paths::new("/work", "/home/me", ["/work"]);
    let report = analyze_ops("cat input.txt > output.txt", Shell::Posix, &paths);

    assert_eq!(report.coverage, Coverage::Complete);
    assert!(report.ops.iter().any(|op| {
        op.op == OpKind::Write && op.target == TargetPath::Exact("/work/output.txt".into())
    }));
}
```

`Paths::new` 依次接收当前目录、用户主目录和工作区根目录列表。内置分析器依据这些信息推导路径，不查询宿主文件系统或环境变量。

## 怎样看报告

逐条检查 `ops` 里的执行位置（`executor`）、目标（`target`）和确定程度（`certainty`）。目标可能是具体路径、通配模式、目录树、动态表达式或范围无法确定的路径集合。未能识别的命令单元列在 `unknown_units` 中。

| `coverage` | 含义 |
| --- | --- |
| `Complete` | 分析器处理了所有已解析的单元，仍可能有动态路径。 |
| `Partial` | 部分命令或语法无法识别，已提取的操作仍可查看。 |
| `Opaque` | 遇到解析限制、动态程序名或影响范围无法确定的操作。 |

**请保留独立的权限检查。** 即使是 `Complete`，也可能漏报或定位错误。运行时展开、符号链接、Shell 启动配置和程序自身的行为都会影响实际结果。详见[已知限制](docs/design/shell-operations.md#limitations)。

## 模块与扩展

| Crate | 用途 |
| --- | --- |
| [shell-cassandra-cli](docs/cli.md) | 输出 JSON 或纯文本的内置分析器 CLI |
| [shell-cassandra-shell](crates/shell/README.md) | 解析 POSIX Shell、PowerShell 和 cmd，跟踪重定向、目录切换、部分只读 Git 命令和单层 SSH |
| [shell-cassandra-core](crates/core/README.md) | 处理 POSIX 和 Windows 路径及通配模式 |
| [shell-cassandra-code](crates/code/README.md) | 读取内联 Python、JavaScript、Ruby 和 Perl 代码，另有[中文 API 文档](crates/code/API.md) |
| [shell-cassandra-ops-yaml](extensions/shell-ops-yaml/README.md) | 按需加载 YAML 命令规则 |

默认启用 `inline`、`ruby` 和 `perl`。关闭默认特性可以省去内联代码分析。需要额外规则时，将实现了 `CommandRuleExt` 的对象传给 `analyze_ops_with`。

## 开发与反馈

```sh
cargo test --workspace --all-features --locked
cargo doc --workspace --all-features --no-deps --locked
```

需要直接查看引擎输出时，可运行 [probe 示例](crates/shell/examples/probe.rs)：

```sh
cargo run --locked -q -p shell-cassandra-shell --example probe -- \
  --shell posix --cwd /work --command "ssh build 'cat /srv/status' > status.txt"
```

在 `--` 后加 `--verbose` 可查看解析出的命令单元。示例中的路径和主机名可以是虚构的。

更多检查见[贡献指南](CONTRIBUTING.md)。涉及安全问题，请先看[安全报告说明](SECURITY.md)。

## 来源与许可证

Shell Cassandra 基于 Camilo Azula 的 [milo-guards](https://github.com/camiloazula/milo-guards) 独立发展，将原有的风险判定接口改为文件操作报告。原作者署名和上游版本见 [NOTICE](NOTICE)。

Shell Cassandra 的原创部分采用 [MIT + NO CLAUDE 许可证（MITNC-1.0）](LICENSE)。这是一份源码可用许可证，其第 2 条将 Anthropic 等主体排除在授权范围之外。

继承自 milo-guards 的代码仍可任选 [MIT](LICENSE-MIT) 或 [Apache-2.0](LICENSE-APACHE) 许可证使用。
