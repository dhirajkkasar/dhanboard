# Security

Dhanboard keeps a household's financial records on its own computer, so a security problem matters here.

## Report a problem privately

Use [Report a vulnerability](https://github.com/dhirajkkasar/dhanboard/security/advisories/new). Only the maintainer sees it.
Please do not open a public issue for it.

Say what someone could do with it, the version (`dhan --version`) and system, and the steps with made-up data. Never send a real
statement, PAN, password or database.

## Which versions are fixed

The latest release. Update to it before you report, if you can.

## What helps to know

- The server listens on this computer only, unless you set it up otherwise. The README covers opening it to other devices with a token.
- The mailbox password and PDF passwords are kept in the system's secret store, never in the database, logs or API answers.
- The database itself is not encrypted. Someone who can sign in as you can read it, so use your disk's encryption.
