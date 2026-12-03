# Security Policy

## Supported versions

Only the latest minor release receives security fixes.

## Reporting a vulnerability

Please do not open a public issue. Report vulnerabilities through GitHub private vulnerability reporting: open the repository's **Security** tab and choose **Report a vulnerability**.

Include the affected version, a description of the issue and, if possible, steps to reproduce it.

## Access modes are a safeguard, not a permission

Access modes (View, Edit, Manage, Admin) are a best-effort check made by the application before a statement is sent. They help prevent mistakes; they do not stop a determined user and are not a substitute for database permissions. Where you need a guarantee, use database-level controls such as read-only roles, separate logins per mode and read-only sessions.

The SQL classifier fails closed: statements it cannot parse or recognise require Admin. Its known limits, such as side-effecting functions missing from the classifier's deny-list, are listed under "Limits" in the [`datagear` crate documentation](crates/datagear/src/lib.rs). Reports of statements that are classified as less privileged than they are are treated as security issues.

## Approvals and library trust are safeguards, not permissions

A saved script can be approved to run in a lower access mode, and a shared library's approvals apply only after you trust it. Both are application safeguards. The approvals and trust files are ordinary files that a local user can edit, so they record what you reviewed; they do not grant or enforce database permissions. A script's approval is tied to what it runs: any change to the script's SQL, variables or dialect, or to a trusted `approvals.toml`, voids it until reviewed again. Changes to the header's name or description and to trailing whitespace do not. Where you need a guarantee, use database-level controls.
