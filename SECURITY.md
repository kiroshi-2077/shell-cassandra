# Reporting security issues

Shell Cassandra predicts filesystem operations from command text. A report can
miss effects or identify the wrong path, including at `Coverage::Complete`.
Keep authorization and runtime isolation independent of this analysis.
See the [known limits](docs/design/shell-operations.md#limitations).

For crashes, excessive resource use or other security-sensitive findings,
use the **Report a vulnerability** option in this repository's Security tab
if available. If no private channel is listed, ask for a private contact
in a public issue and withhold the reproducer until a channel is available.
Please direct Shell Cassandra reports to this project's maintainers.

Include the revision, enabled features, shell dialect, a minimal synthetic
input and expected versus observed behavior. Redact credentials, hostnames,
account names and private paths. The probe prints raw arguments and the
original command. Avoid attaching full session logs.

Ordinary parsing discrepancies can be reported with a sanitized example
following the [contribution guide](CONTRIBUTING.md).
