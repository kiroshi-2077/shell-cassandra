# Shellscope

[English](README.md) · [报告结构](docs/design/shell-operations.md) · [参与开发](CONTRIBUTING.md)

Shellscope 是一个 Rust 静态分析库。输入一条命令、Shell 类型和目录信息，就能在执行前查看它可能读取或修改哪些文件。

例如，在 `/work` 目录里输入 `ssh build 'cat /srv/status' > status.txt`。重定向写在引号外，文件会落在本地。Shellscope 会把这两次操作分开列出。

| 执行位置 | 操作 | 目标 |
| --- | --- | --- |
| SSH 主机 `build` | 读取 | `/srv/status` |
| 本地 Shell | 写入 | `/work/status.txt` |

## 快速体验

准备好 [rustup](https://rustup.rs/) 和编译 tree-sitter 语法所需的 C 编译器。仓库固定使用 Rust 1.99.1。在仓库根目录用 POSIX Shell 运行以下命令。

```sh
cargo run --locked -q -p shellscope-shell --example probe -- \
  --shell posix --cwd /work --command "ssh build 'cat /srv/status' > status.txt"
```

示例只解析文本并打印报告，不会连接服务器、读取目标文件或创建 `status.txt`。在 `--` 后加 `--verbose` 可查看解析出的命令单元。也支持 `--shell powershell` 和 `--shell cmd`。

## 在 Rust 中使用

当前通过源码接入，API 仍可能变化。如果应用目录与 `shellscope-public` 并列，在应用的 `Cargo.toml` 中加入以下依赖。目录名不同时请按实际路径调整。

```toml
[dependencies]
shellscope-shell = { path = "../shellscope-public/crates/shell" }
```

```rust
use shellscope_shell::{analyze_ops, Coverage, OpKind, Paths, Shell, TargetPath};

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
| [shellscope-shell](crates/shell/README.md) | 解析 POSIX Shell、PowerShell 和 cmd，跟踪重定向、目录切换、部分只读 Git 命令和单层 SSH |
| [shellscope-core](crates/core/README.md) | 处理 POSIX 和 Windows 路径及通配模式 |
| [shellscope-code](crates/code/README.md) | 读取内联 Python、JavaScript、Ruby 和 Perl 代码，另有[中文 API 文档](crates/code/API.md) |
| [shellscope-ops-yaml](extensions/shell-ops-yaml/README.md) | 按需加载 YAML 命令规则 |

默认启用 `inline`、`ruby` 和 `perl`。关闭默认特性可以省去内联代码分析。需要额外规则时，将实现了 `CommandRuleExt` 的对象传给 `analyze_ops_with`。

## 开发与反馈

```sh
cargo test --workspace --all-features --locked
cargo doc --workspace --all-features --no-deps --locked
```

更多检查见[贡献指南](CONTRIBUTING.md)。涉及安全问题，请先看[安全报告说明](SECURITY.md)。

## 来源与许可证

Shellscope 基于 Camilo Azula 的 [milo-guards](https://github.com/camiloazula/milo-guards) 独立发展，将原有的风险判定接口改为文件操作报告。原作者署名和上游版本见 [NOTICE](NOTICE)。

可任选 [MIT](LICENSE-MIT) 或 [Apache-2.0](LICENSE-APACHE) 许可证使用。
