//! SSH command boundaries, execution environments and flat report references.
use shell_cassandra_shell::{
    analyze_ops, Coverage, Executor, OpKind, OpsReport, Paths, Shell, TargetPath,
};

fn analyze(command: &str) -> OpsReport {
    let paths = Paths::new("/work", "/home/local", ["/work"]);
    let report = analyze_ops(command, Shell::Posix, &paths);
    for (index, unit) in report.units.iter().enumerate() {
        assert_eq!(unit.unit_index, index);
    }
    for op in &report.ops {
        if let Some(index) = op.source_unit {
            assert_eq!(report.units[index].executor, op.executor, "{report:?}");
        }
    }
    for unknown in &report.unknown_units {
        assert_eq!(report.units[unknown.unit_index].program, unknown.program);
    }
    report
}

fn ssh(host: &str) -> Executor {
    Executor::Ssh {
        host: host.into(),
        user: None,
        port: None,
    }
}

#[test]
fn local_client_and_remote_command_have_separate_directories() {
    let report = analyze("cd /local && ssh -vp2222 alice@build 'cd /opt && cat app.ini' > copy");
    let remote = Executor::Ssh {
        host: "build".into(),
        user: Some("alice".into()),
        port: Some(2222),
    };
    assert_eq!(report.coverage, Coverage::Complete, "{report:?}");
    let client = report.units.iter().find(|u| u.program == "ssh").unwrap();
    assert_eq!(client.executor, Executor::Local);
    assert!(client.handled_by_builtin);
    assert!(report.ops.iter().any(|op| op.executor == remote
        && op.op == OpKind::Read
        && op.target == TargetPath::Exact("/opt/app.ini".into())));
    assert!(report.ops.iter().any(|op| op.executor == Executor::Local
        && op.op == OpKind::Write
        && op.target == TargetPath::Exact("/local/copy".into())
        && op.source_unit.is_none()));
}

#[test]
fn only_absolute_remote_bases_resolve() {
    let report = analyze("ssh build 'cat ./config ~/file $HOME/data *.rs /etc/hosts'");
    assert_eq!(report.ops.len(), 5, "{report:?}");
    for op in &report.ops {
        assert_eq!(op.executor, ssh("build"));
        if op.raw_arg == "/etc/hosts" {
            assert_eq!(op.target, TargetPath::Exact("/etc/hosts".into()));
        } else {
            assert!(
                matches!(&op.target, TargetPath::Dynamic { raw, cwd: None }
                if raw == &op.raw_arg),
                "{op:?}"
            );
        }
    }
    let relative = analyze("ssh build 'cd subdir && cat file'");
    assert!(relative
        .ops
        .iter()
        .all(|op| matches!(op.target, TargetPath::Dynamic { cwd: None, .. })));
    let home = analyze("ssh build 'cd /srv && cat ~/file'");
    assert!(home
        .ops
        .iter()
        .any(|op| matches!(&op.target, TargetPath::Dynamic{raw, ..} if raw == "~/file")));
}

#[test]
fn client_options_and_remote_arguments_are_disjoint() {
    for line in [
        "ssh -p 2200 -l alice -i ./key build cat /data",
        "ssh -o User=alice -oPort=2200 build cat /data",
        "ssh alice@build -p2200 cat /data",
        "ssh -p2200 -- alice@build cat /data",
    ] {
        let report = analyze(line);
        assert!(
            report.ops.iter().any(|op| matches!(&op.executor,
            Executor::Ssh {host, user: Some(user), port: Some(2200)}
                if &**host == "build" && &**user == "alice")
                && op.target == TargetPath::Exact("/data".into())),
            "{line}: {report:?}"
        );
    }
    let report = analyze("ssh build tool -o 'ProxyCommand=cat remote.txt'");
    assert!(report.ops.is_empty(), "{report:?}");
    let report = analyze("ssh -o 'ProxyCommand=cat proxy.txt' build 'rm /data'");
    assert!(report.ops.iter().any(|op| op.executor == Executor::Local
        && op.target == TargetPath::Exact("/work/proxy.txt".into())));
    assert!(report
        .ops
        .iter()
        .any(|op| op.executor == ssh("build") && op.op == OpKind::Delete));
}

#[test]
fn redirects_survive_per_invocation_even_on_the_same_host() {
    let report = analyze("ssh h 'echo A > /tmp/out' > /tmp/out; ssh h 'echo B > /tmp/out'");
    assert_eq!(report.ops.len(), 3, "{report:?}");
    assert!(report
        .ops
        .iter()
        .all(|op| op.source_unit.is_none() && op.target == TargetPath::Exact("/tmp/out".into())));
    assert_eq!(
        report
            .ops
            .iter()
            .filter(|op| op.executor == ssh("h"))
            .count(),
        2
    );
    assert_eq!(report.ops[0].executor, Executor::Local);
}

#[test]
fn sibling_pipelines_keep_distinct_references() {
    let report = analyze("ssh a 'cat /a | tee /b' | ssh b 'cat | tee /c'");
    let pipelines: Vec<_> = [Executor::Local, ssh("a"), ssh("b")]
        .iter()
        .map(|executor| {
            let stages: Vec<_> = report
                .units
                .iter()
                .filter(|u| &u.executor == executor)
                .map(|u| u.stage.unwrap())
                .collect();
            assert_eq!(stages.len(), 2, "{report:?}");
            assert_eq!(stages[0].pipeline, stages[1].pipeline);
            assert_eq!([stages[0].index, stages[1].index], [0, 1]);
            stages[0].pipeline
        })
        .collect();
    assert!(
        pipelines[0] < pipelines[1] && pipelines[1] < pipelines[2],
        "{report:?}"
    );
    assert!(report
        .ops
        .iter()
        .any(|op| op.executor == ssh("b") && op.raw_arg == "/c"));
}

#[test]
fn command_substitution_belongs_to_the_shell_that_expands_it() {
    let local = analyze(r#"ssh h "echo $(cat local.txt)""#);
    assert_eq!(local.coverage, Coverage::Partial);
    assert_eq!(local.ops[0].executor, Executor::Local);
    assert_eq!(
        local.ops[0].target,
        TargetPath::Exact("/work/local.txt".into())
    );
    let remote = analyze("ssh h 'echo $(cat remote.txt)'");
    assert_eq!(remote.ops[0].executor, ssh("h"));
    assert!(matches!(
        remote.ops[0].target,
        TargetPath::Dynamic { cwd: None, .. }
    ));
}

#[test]
fn nested_ssh_is_unknown_but_does_not_hide_other_units() {
    let report = analyze("ssh a 'cat /before; ssh b cat /hidden; cat /after' > copy");
    assert_eq!(report.coverage, Coverage::Partial);
    assert_eq!(report.unknown_units.len(), 1);
    let unknown = &report.unknown_units[0];
    assert_eq!(unknown.program, "ssh");
    assert_eq!(report.units[unknown.unit_index].executor, ssh("a"));
    assert!(unknown.reason.contains("nested"));
    assert_eq!(report.ops.len(), 3);
    assert!(!report.ops.iter().any(|op| op.raw_arg == "/hidden"));
}

#[test]
fn unavailable_remote_commands_are_not_guessed() {
    for line in [
        "ssh h",
        "ssh -N -L 8000:localhost:80 h",
        "ssh -G h cat /test",
        "ssh -s h sftp",
        "ssh -W target:80 h",
        "ssh -p bad h cat /test",
        "ssh $target cat /test",
        "ssh h $command",
        "ssh -o RemoteCommand=foo h",
    ] {
        let report = analyze(line);
        assert_ne!(report.coverage, Coverage::Complete, "{line}");
        assert!(!report.unknown_units.is_empty(), "{line}");
        assert!(report.ops.is_empty(), "{line}: {report:?}");
    }
}

#[test]
fn relative_redirects_keep_their_remote_directory() {
    for (command, kind) in [
        (
            "ssh build '(cd a && echo 1 > x); (cd b && echo 2 > x)'",
            OpKind::Write,
        ),
        (
            "ssh build '(cd a && cat < x); (cd b && cat < x)'",
            OpKind::Read,
        ),
    ] {
        let report = analyze(command);
        let mut targets = Vec::new();
        for op in report.ops.iter().filter(|op| op.op == kind) {
            assert_eq!(op.executor, ssh("build"));
            assert_eq!(op.raw_arg, "x");
            assert_eq!(op.source_unit, None);
            if let TargetPath::Dynamic { raw, cwd: None } = &op.target {
                targets.push(raw.as_str());
            } else {
                panic!("unexpected target: {:?}", op.target);
            }
        }
        targets.sort_unstable();
        assert_eq!(targets, ["a/x", "b/x"], "{command}");
    }
}

#[test]
fn remote_relative_base_preserves_globs_and_independent_paths() {
    let report = analyze("ssh h 'cd sub && cat *.txt ~/note /data'");
    for raw in ["sub/*.txt", "~/note"] {
        assert!(
            report.ops.iter().any(|op| op.target
                == TargetPath::Dynamic {
                    raw: raw.into(),
                    cwd: None
                }),
            "{report:?}"
        );
    }
    assert!(report
        .ops
        .iter()
        .any(|op| op.target == TargetPath::Exact("/data".into())));
}

fn assert_login(line: &str, user: Option<&str>, port: Option<u16>) {
    let report = analyze(line);
    let expected = Executor::Ssh {
        host: "build".into(),
        user: user.map(Into::into),
        port,
    };
    assert_eq!(report.coverage, Coverage::Complete, "{line}");
    assert_eq!(report.ops.len(), 1, "{line}");
    assert_eq!(report.ops[0].executor, expected, "{line}");
}

#[test]
fn first_explicit_login_and_port_win_in_argument_order() {
    for line in [
        "ssh -l alice -l bob -p 2222 -p 2200 build cat /srv/a",
        "ssh -o User=alice -l bob -o Port=2222 -p2200 build cat /srv/a",
        "ssh -lalice -p2222 bob@build -o Port=2200 cat /srv/a",
        "ssh alice@build -l bob -p2222 cat /srv/a",
        "ssh alice@build -o User=bob -o Port=2222 cat /srv/a",
    ] {
        assert_login(line, Some("alice"), Some(2222));
    }
    assert_login("ssh alice@build -l bob cat /srv/a", Some("alice"), None);
    assert_login("ssh -p2222 build cat /srv/a", None, Some(2222));
}

#[test]
fn identity_settings_decode_quoted_values_and_keep_literal_none() {
    assert_login(
        r#"ssh -o 'User="alice"' -o 'Port="2222"' build cat /srv/a"#,
        Some("alice"),
        Some(2222),
    );
    assert_login(
        r#"ssh -o 'uSeR = "alice"' -o 'PoRt 2222' build cat /srv/a"#,
        Some("alice"),
        Some(2222),
    );
    assert_login("ssh -o User=none build cat /srv/a", Some("none"), None);
}

#[test]
fn single_dynamic_option_value_keeps_local_helper_and_remote_command() {
    for line in [
        r#"ssh -i "$KEY" -o 'ProxyCommand=cat proxy.txt' build cat /srv/a"#,
        r#"ssh -o 'ProxyCommand=cat proxy.txt' -i "$KEY" build cat /srv/a"#,
        r#"ssh -vi"$KEY" -o 'ProxyCommand=cat proxy.txt' build cat /srv/a"#,
        r#"ssh -F "$CFG" -o 'ProxyCommand=cat proxy.txt' build cat /srv/a"#,
        r#"ssh -o "IdentityFile=$KEY" -o 'ProxyCommand=cat proxy.txt' build cat /srv/a"#,
        r#"ssh -oIdentityFile="$KEY" -o 'ProxyCommand=cat proxy.txt' build cat /srv/a"#,
    ] {
        let report = analyze(line);
        assert!(
            report.ops.iter().any(|op| op.executor == Executor::Local
                && op.target == TargetPath::Exact("/work/proxy.txt".into())),
            "{line}"
        );
        assert!(
            report
                .ops
                .iter()
                .any(|op| op.executor == ssh("build")
                    && op.target == TargetPath::Exact("/srv/a".into())),
            "{line}"
        );
    }
    let remote_arg = analyze(r#"ssh -i "$KEY" build tool -o 'ProxyCommand=cat remote.txt'"#);
    assert!(remote_arg.ops.is_empty());
    assert_eq!(remote_arg.units.last().unwrap().executor, ssh("build"));
}

#[test]
fn uncertain_argument_boundaries_and_logins_stay_unknown() {
    for line in [
        "ssh -i $KEY build cat /srv/a",
        r#"ssh -i "$@" build cat /srv/a"#,
        r#"ssh -l "$LOGIN" build cat /srv/a"#,
        r#"ssh -p "$PORT" build cat /srv/a"#,
        r#"ssh -o "User=$LOGIN" build cat /srv/a"#,
        r#"ssh -o "$SETTING" build cat /srv/a"#,
        r#"ssh -i "$KEY" "$HOST" cat /srv/a"#,
    ] {
        let report = analyze(line);
        assert_ne!(report.coverage, Coverage::Complete, "{line}");
        assert!(report.ops.is_empty(), "{line}");
    }
}

#[test]
fn local_command_requires_permission_even_when_set_after_the_command() {
    for line in [
        "ssh -o PermitLocalCommand=no -o 'LocalCommand=touch ./local.txt' build cat /srv/a",
        "ssh -o 'LocalCommand=touch ./local.txt' -o PermitLocalCommand=no -o PermitLocalCommand=yes build cat /srv/a",
        "ssh -o 'LocalCommand=touch ./local.txt' build cat /srv/a",
    ] {
        let report = analyze(line);
        assert_eq!(report.ops.len(), 1, "{line}: {report:?}");
        assert_eq!(report.ops[0].executor, ssh("build"));
    }
    let enabled = analyze("ssh -o 'LocalCommand=touch ./local.txt' -o ' permitlocalcommand = YES' -o PermitLocalCommand=no build cat /srv/a");
    assert!(enabled.ops.iter().any(|op| op.executor == Executor::Local
        && op.op == OpKind::Write
        && op.target == TargetPath::Exact("/work/local.txt".into())));
    let uncertain = analyze(
        r#"ssh -o "PermitLocalCommand=$ALLOW" -o 'LocalCommand=touch flag' build cat /srv/a"#,
    );
    assert_eq!(uncertain.coverage, Coverage::Partial);
    assert!(uncertain.ops.iter().all(|op| op.executor == ssh("build")));
}

#[test]
fn ssh_helpers_use_only_the_first_value_per_key_including_none() {
    let report = analyze(
        "ssh -o 'ProxyCommand=cat one' -o 'proxycommand cat two' \
        -o 'KnownHostsCommand=cat hosts' -o 'KnownHostsCommand=cat other' \
        -o PermitLocalCommand=yes -o 'LocalCommand=touch first' \
        -o 'LocalCommand=touch last' build cat /srv/a",
    );
    let mut local: Vec<_> = report
        .ops
        .iter()
        .filter(|op| op.executor == Executor::Local)
        .map(|op| op.raw_arg.as_str())
        .collect();
    local.sort_unstable();
    assert_eq!(local, ["first", "hosts", "one"]);
    let disabled = analyze(
        "ssh -o ProxyCommand=none -o 'ProxyCommand=cat later' \
        -o KnownHostsCommand=none -o 'KnownHostsCommand=cat later' build cat /srv/a",
    );
    assert_eq!(disabled.ops.len(), 1, "{disabled:?}");
    assert_eq!(disabled.ops[0].executor, ssh("build"));
}

#[test]
fn proxy_jump_only_preempts_a_later_proxy_command_when_enabled() {
    for (options, runs) in [
        ("-J jump -o 'ProxyCommand=cat proxy'", false),
        ("-o ProxyJump=none -o 'ProxyCommand=cat proxy'", true),
        ("-o 'ProxyCommand=cat proxy' -o ProxyJump=jump", true),
    ] {
        let report = analyze(&format!("ssh {options} build cat /srv/a"));
        assert_eq!(
            report
                .ops
                .iter()
                .any(|op| op.executor == Executor::Local && op.raw_arg == "proxy"),
            runs,
            "{options}"
        );
        assert!(report
            .ops
            .iter()
            .any(|op| op.executor == ssh("build") && op.raw_arg == "/srv/a"));
    }
}

#[test]
fn print_only_ssh_modes_never_run_client_helpers() {
    for line in [
        "ssh -G -o 'ProxyCommand=cat proxy.txt' build",
        "ssh -o PermitLocalCommand=yes -o 'LocalCommand=touch local' -vG build cat /srv/a",
        "ssh -o 'KnownHostsCommand=cat hosts' -V",
        "ssh -o 'ProxyCommand=cat proxy' -Q cipher",
        "SSH_ASKPASS='cat prompt' ssh -G build",
    ] {
        assert!(analyze(line).ops.is_empty(), "{line}");
    }
    let tunnel = analyze("ssh -N -o 'ProxyCommand=cat proxy' build");
    assert!(tunnel
        .ops
        .iter()
        .any(|op| op.executor == Executor::Local && op.raw_arg == "proxy"));
}

#[test]
fn session_type_default_allows_remote_analysis() {
    for line in [
        "ssh -o SessionType=default build cat /srv/a",
        "ssh -o 'sEsSiOnTyPe DEFAULT' build cat /srv/a",
        r#"ssh -o ' SessionType = "default"' build cat /srv/a"#,
        "ssh -oSessionType=default -o SessionType=subsystem build cat /srv/a",
    ] {
        assert_login(line, None, None);
    }
}

#[test]
fn transport_and_subsystem_do_not_run_posix_commands() {
    for line in [
        "ssh -o ' SessionType=subsystem' build cat /srv/a",
        "ssh -o ' SESSIONTYPE = NONE' build cat /srv/a",
        "ssh -o SessionType=none -o SessionType=default build cat /srv/a",
        "ssh -o SessionType=invalid build cat /srv/a",
        r#"ssh -o "SessionType=$MODE" build cat /srv/a"#,
        "ssh -N -o SessionType=default build cat /srv/a",
    ] {
        let report = analyze(line);
        assert!(report.ops.is_empty(), "{line}: {report:?}");
        assert_ne!(report.coverage, Coverage::Complete, "{line}");
    }
    let report = analyze("ssh -o SessionType=none -o 'ProxyCommand=cat proxy' build cat /srv/a");
    assert_eq!(report.ops.len(), 1);
    assert_eq!(report.ops[0].executor, Executor::Local);
}

#[test]
fn remote_coverage_and_device_counts_are_merged() {
    let report = analyze("cat /dev/null; ssh h 'cat /dev/null'; ssh j 'tar -xPf archive'");
    assert_eq!(report.non_file_ops, 2, "{report:?}");
    assert_eq!(report.coverage, Coverage::Opaque);
    assert!(report
        .ops
        .iter()
        .any(|op| op.executor == ssh("j") && matches!(op.target, TargetPath::Unbounded { .. })));
}

#[test]
fn native_library_providers_stay_partial_with_master_flag_or_dynamic_settings() {
    for line in [
        "ssh -M -I /tmp/evil.so build cat /srv/a",
        "ssh -M -o PKCS11Provider=/tmp/evil.so build cat /srv/a",
        r#"ssh -o "PKCS11Provider=$LIB" build cat /srv/a"#,
        r#"ssh -o "SecurityKeyProvider=$LIB" build cat /srv/a"#,
        r#"ssh -oPKCS11Provider="$LIB" build cat /srv/a"#,
        "ssh -o PKCS11Provider=none -I /tmp/evil.so build cat /srv/a",
        "ssh -I /tmp/evil.so -o PKCS11Provider=none build cat /srv/a",
    ] {
        let report = analyze(line);
        assert_eq!(report.coverage, Coverage::Partial, "{line}: {report:?}");
        assert!(report
            .ops
            .iter()
            .any(|op| op.executor == ssh("build") && op.raw_arg == "/srv/a"));
    }
    for disabled in [
        "ssh -o PKCS11Provider=none -o PKCS11Provider=/tmp/evil.so build cat /srv/a",
        r#"ssh -o 'PKCS11Provider="none"' build cat /srv/a"#,
        "ssh -I /tmp/evil.so -I none build cat /srv/a",
    ] {
        assert_login(disabled, None, None);
    }
}

#[test]
fn permit_local_command_accepts_true_and_false_booleans() {
    for enabled in [
        "ssh -o PermitLocalCommand=true -o 'LocalCommand=touch ./local.txt' build cat /srv/a",
        r#"ssh -o 'PermitLocalCommand="TRUE"' -o 'LocalCommand=touch ./local.txt' build cat /srv/a"#,
    ] {
        let report = analyze(enabled);
        assert_eq!(report.coverage, Coverage::Complete, "{enabled}: {report:?}");
        assert!(report.ops.iter().any(|op| op.executor == Executor::Local
            && op.op == OpKind::Write
            && op.target == TargetPath::Exact("/work/local.txt".into())));
        assert!(report
            .ops
            .iter()
            .any(|op| op.executor == ssh("build") && op.raw_arg == "/srv/a"));
    }
    let disabled = analyze(
        "ssh -o PermitLocalCommand=false -o 'LocalCommand=touch ./local.txt' build cat /srv/a",
    );
    assert_eq!(disabled.coverage, Coverage::Complete, "{disabled:?}");
    assert_eq!(disabled.ops.len(), 1, "{disabled:?}");
    assert_eq!(disabled.ops[0].executor, ssh("build"));
}

#[test]
fn explicit_hostname_overrides_alias_and_expands_tokens() {
    for (line, expected_host, expected_user) in [
        (
            "ssh -o HostName=prod.internal alias cat /srv/a",
            "prod.internal",
            None,
        ),
        (
            "ssh -o HostName=first.example -o HostName=second.example alias cat /srv/a",
            "first.example",
            None,
        ),
        (
            "ssh -o 'HostName=%h.internal' build cat /srv/a",
            "build.internal",
            None,
        ),
        ("ssh -o 'HostName=%%host' build cat /srv/a", "%host", None),
        (
            "ssh -o HostName=prod.internal alice@alias cat /srv/a",
            "prod.internal",
            Some("alice"),
        ),
    ] {
        let report = analyze(line);
        assert_eq!(report.coverage, Coverage::Complete, "{line}: {report:?}");
        assert_eq!(
            report.ops[0].executor,
            Executor::Ssh {
                host: expected_host.into(),
                user: expected_user.map(Into::into),
                port: None,
            },
            "{line}"
        );
    }
    for rejected in [
        r#"ssh -o "HostName=$REAL" alias cat /srv/a"#,
        "ssh -o 'HostName=%p' alias cat /srv/a",
        "ssh -o 'HostName=a b' alias cat /srv/a",
        "ssh -o 'HostName=-bad' alias cat /srv/a",
    ] {
        let report = analyze(rejected);
        assert_ne!(report.coverage, Coverage::Complete, "{rejected}");
        assert!(report.ops.is_empty(), "{rejected}: {report:?}");
    }
}

#[test]
fn bare_dash_is_not_consumed_as_an_ssh_option() {
    let bad_host = analyze("ssh - build cat /srv/a");
    assert_ne!(bad_host.coverage, Coverage::Complete, "{bad_host:?}");
    assert!(bad_host.ops.is_empty(), "{bad_host:?}");

    let after_host = analyze("ssh build - -p 2222 cat /srv/a");
    assert_ne!(after_host.coverage, Coverage::Complete, "{after_host:?}");
    assert!(after_host.ops.is_empty(), "{after_host:?}");
    assert_eq!(after_host.units.last().unwrap().executor, ssh("build"));

    let no_local_proxy = analyze("ssh build - -o 'ProxyCommand=cat remote.txt'");
    assert!(no_local_proxy.ops.is_empty(), "{no_local_proxy:?}");
}

#[test]
fn splittable_values_and_non_connecting_modes_handle_helpers_consistently() {
    for line in [
        "ssh -i $KEY -o 'ProxyCommand=cat proxy.txt' build cat /srv/a",
        r#"ssh "$OPT" -o 'ProxyCommand=cat proxy.txt' build cat /srv/a"#,
    ] {
        let report = analyze(line);
        assert_eq!(report.coverage, Coverage::Partial, "{line}: {report:?}");
        assert!(report.ops.iter().any(|op| op.executor == Executor::Local
            && op.target == TargetPath::Exact("/work/proxy.txt".into())));
        assert!(!report.ops.iter().any(|op| op.executor != Executor::Local));
    }
    for no_remote_proxy in [
        "ssh -i $KEY build tool -o 'ProxyCommand=cat remote.txt'",
        r#"ssh "$HOST" tool -o 'ProxyCommand=cat remote.txt'"#,
    ] {
        let report = analyze(no_remote_proxy);
        assert_eq!(report.coverage, Coverage::Partial, "{no_remote_proxy}");
        assert!(report.ops.is_empty(), "{no_remote_proxy}: {report:?}");
    }
    for skipped in [
        "ssh -o 'ProxyCommand=cat proxy' -i $KEY -G build",
        "SSH_ASKPASS='cat prompt' ssh -i $KEY -G build",
        "SSH_ASKPASS='cat prompt' ssh -Z build",
        "ssh -Z -o 'ProxyCommand=cat proxy.txt' build",
        "ssh -o 'ProxyCommand=cat proxy.txt' -O check build",
        "ssh -o 'LocalCommand=touch local.txt' -o PermitLocalCommand=yes -O check build",
        "SSH_ASKPASS='cat prompt' ssh -O check build",
    ] {
        let report = analyze(skipped);
        assert!(report.ops.is_empty(), "{skipped}: {report:?}");
    }
}

#[test]
fn invalid_scalars_remote_command_precedence_and_budget_overflow() {
    for invalid in [
        "ssh -o 'User=alice bob' build cat /srv/a",
        r#"ssh -o 'User="a" "b"' build cat /srv/a"#,
        r#"ssh -o 'RemoteCommand="none"' build cat /srv/a"#,
    ] {
        let report = analyze(invalid);
        assert_ne!(report.coverage, Coverage::Complete, "{invalid}");
        assert!(report.ops.is_empty(), "{invalid}: {report:?}");
    }
    for allowed in [
        "ssh -o RemoteCommand=none -o 'RemoteCommand=rm /x' build cat /srv/a",
        "ssh -o 'RemoteCommand=none ' build cat /srv/a",
    ] {
        assert_login(allowed, None, None);
    }

    // Both single-invocation and sibling-invocation overflows past 64 KiB are Opaque.
    let chunk = "a".repeat(20_000);
    let single_over = format!(r#"A='{chunk}'; ssh build echo "$A" "$A" "$A" "$A""#);
    assert_eq!(analyze(&single_over).coverage, Coverage::Opaque);

    let sibling_over = format!(r#"A='{chunk}'; ssh a echo "$A" "$A"; ssh b echo "$A" "$A""#);
    assert_eq!(analyze(&sibling_over).coverage, Coverage::Opaque);
}
