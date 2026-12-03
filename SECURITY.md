# Security Policy

## Supported versions

Only the latest minor release receives security fixes.

## Reporting a vulnerability

Please do not open a public issue. Report vulnerabilities through GitHub private vulnerability reporting: open the repository's **Security** tab and choose **Report a vulnerability**.

Include the affected version, a description of the issue and, if possible, steps to reproduce it.

## Access modes are a safeguard, not a permission

Access modes (View, Edit, Manage, Admin) are a best-effort check made by the application before a statement is sent. They help prevent mistakes; they do not stop a determined user and are not a substitute for database permissions. Where you need a guarantee, use database-level controls such as read-only roles, separate logins per mode and read-only sessions.

The SQL classifier fails closed: statements it cannot parse or recognise require Admin. Its known limits, such as side-effecting functions called from a `SELECT`, are listed under "Limits" in the [`dbc-gear` crate documentation](crates/datagear/src/lib.rs). Reports of statements that are classified as less privileged than they are are treated as security issues.
