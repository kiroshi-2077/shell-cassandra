// Modified for Shell Cassandra from milo-guards. See NOTICE.
//! The files a program writes by an option: the AWS command line, the download tools, and wget.

use super::copy_tools::{tool_operands, AWS_VALUED};
use crate::powershell::Params;
use crate::unit::{option_values, Arg};

/// The commands of the AWS command line that take the file they write what
/// they get into as their last operand, by their service and name: the
/// object of a bucket (`s3api`'s and `mediastore-data`'s), a function's
/// response, an API's export or SDK, a Glacier job's output, speech, a
/// model's, an endpoint's or a bot's answer, a stream's media and a package's
/// asset, after the options the command takes.
const AWS_OUTFILES: [(&str, &str); 15] = [
    ("s3api", "get-object"),
    ("s3api", "get-object-torrent"),
    ("s3api", "select-object-content"),
    ("lambda", "invoke"),
    ("apigateway", "get-sdk"),
    ("apigateway", "get-export"),
    ("apigatewayv2", "export-api"),
    ("glacier", "get-job-output"),
    ("polly", "synthesize-speech"),
    ("bedrock-runtime", "invoke-model"),
    ("sagemaker-runtime", "invoke-endpoint"),
    ("kinesis-video-media", "get-media"),
    ("mediastore-data", "get-object"),
    ("codeartifact", "get-package-version-asset"),
    ("lexv2-runtime", "recognize-utterance"),
];

/// The file a command of the AWS command line writes what it gets into
/// ([`AWS_OUTFILES`]): its last operand, or, when an option the guard does
/// not know may have taken a word as its value, every operand after the
/// command.
pub(super) fn outfiles(key: &str, args: &[Arg]) -> Vec<Arg> {
    if key != "aws" {
        return Vec::new();
    }
    let (all, unsure) = tool_operands(args, &AWS_VALUED);
    let (Some(service), Some(name)) = (
        all.first().and_then(Arg::known),
        all.get(1).and_then(Arg::known),
    ) else {
        return Vec::new();
    };
    if !AWS_OUTFILES.contains(&(service, name)) {
        return Vec::new();
    }
    let rest = all.get(2..).unwrap_or_default();
    if unsure {
        rest.to_vec()
    } else {
        rest.last().cloned().into_iter().collect()
    }
}

/// The files a download tool saves to besides curl's and wget's: aria2c's
/// `-o` in its `-d` folder (or in the working directory), `HTTPie`'s and
/// xh's `-o` (`--output`) when it downloads, `bitsadmin /transfer`'s local
/// name (the word after each URL), and the `-Destination` of a
/// `Start-BitsTransfer` that downloads (its `-Source` an address).
pub(crate) fn saved_to(key: &str, args: &[Arg]) -> Vec<Arg> {
    match key {
        // Its `-d` folder, and in it its `-o` name, the names `-O` gives the
        // files of a torrent, or the last part of each address it fetches;
        // past what the guard can name, the folder. And the files it logs to
        // and keeps state in.
        "aria2c" => {
            let (dir, out, indexed) = crate::detect::transfers::aria2c_where(args);
            let mut names: Vec<Arg> = out.into_iter().chain(indexed).collect();
            if names.is_empty() {
                names.extend(
                    args.iter()
                        .filter_map(Arg::known)
                        .filter(|text| text.contains("://"))
                        .filter_map(crate::detect::remote_name)
                        .map(|name| Arg::Known(name.to_string())),
                );
            }
            let mut files = match dir {
                Some(dir) if names.is_empty() => vec![match dir.known() {
                    Some(dir) => Arg::Known(format!("{dir}/")),
                    None => Arg::Unknown(format!("{}/", dir.text())),
                }],
                Some(dir) => names
                    .iter()
                    .map(|name| match (dir.known(), name.known()) {
                        (Some(dir), Some(name)) => Arg::Known(format!("{dir}/{name}")),
                        _ => Arg::Unknown(format!("{}/{}", dir.text(), name.text())),
                    })
                    .collect(),
                None => names,
            };
            files.extend(crate::detect::transfers::aria2c_logged_to(args));
            files
        }
        // `-o` (`--output`), alone or in a cluster after `-d` (`-do f`).
        "http" | "https" | "xh" => option_values(args, "o", &["output"], "oaAps"),
        "bitsadmin" => {
            let transfer = args.iter().any(|arg| {
                arg.known()
                    .is_some_and(|text| text.eq_ignore_ascii_case("/transfer"))
            });
            if !transfer {
                return Vec::new();
            }
            args.windows(2)
                .filter(|pair| pair[0].known().is_some_and(|text| text.contains("://")))
                .map(|pair| pair[1].clone())
                .collect()
        }
        // A download: its source is an address, and it is no upload.
        "start-bitstransfer" => {
            let params = Params::read(args);
            let source = params
                .values(&["source"])
                .first()
                .copied()
                .or_else(|| params.positional.first().copied());
            let upload = params.values(&["transfertype"]).iter().any(|kind| {
                kind.known()
                    .is_some_and(|kind| kind.eq_ignore_ascii_case("upload"))
            });
            if upload
                || !source
                    .and_then(Arg::known)
                    .is_some_and(|text| text.contains("://"))
            {
                return Vec::new();
            }
            let mut files: Vec<Arg> = params
                .values(&["destination"])
                .into_iter()
                .cloned()
                .collect();
            if files.is_empty() {
                files.extend(params.positional.get(1).map(|arg| (*arg).clone()));
            }
            files
        }
        _ => Vec::new(),
    }
}

/// A wgetrc command `wget -e` runs that the guard does not read: one but a
/// send of a file it reads (`post_file`, `body_file`) and the few that only
/// change how wget fetches (`robots = off`, retries, waits, timeouts, the
/// user agent, certificate checks, recursion and its depth).
pub(super) fn unread_wget_command(args: &[Arg]) -> Option<Arg> {
    const READ: [&str; 29] = [
        "postfile",
        "bodyfile",
        "robots",
        "tries",
        "timeout",
        "wait",
        "waitretry",
        "randomwait",
        "useragent",
        "checkcertificate",
        "recursive",
        "reclevel",
        "noparent",
        "retryconnrefused",
        "verbose",
        // Where wget connects through, and how it reports and paces.
        "useproxy",
        "httpproxy",
        "httpsproxy",
        "ftpproxy",
        "noproxy",
        "quiet",
        "limitrate",
        "dnstimeout",
        "connecttimeout",
        "readtimeout",
        "inet4only",
        "inet6only",
        "continue",
        "timestamping",
    ];
    // A command only known when it runs is one the guard does not read.
    let written = &crate::detect::transfers::expanded("wget", args);
    if let Some(unknown) =
        option_values(written, "e", &["execute"], crate::detect::send::WGET_VALUES)
            .into_iter()
            .find(|command| command.known().is_none())
    {
        return Some(unknown);
    }
    crate::detect::send::wget_commands(args)
        .into_iter()
        .find(|(name, _)| !READ.contains(&name.as_str()))
        .map(|(name, value)| Arg::Known(format!("{name}={value}")))
}
