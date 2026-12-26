# Security

GeppIO is in beta. Its security boundaries are described in [docs/architecture/security.md](docs/architecture/security.md) and, for plugins, in [docs/architecture/plugins.md](docs/architecture/plugins.md).

## Reporting a problem

Report a security problem privately, through this repository's private vulnerability report: the **Security** tab, **Report a vulnerability**. Do not open a public Issue, pull request or comment about it.

Say, as far as you know:

- the version (the release tag, or the commit if you built it yourself) and the system;
- what is affected and how to reproduce it, step by step;
- what an attacker gains, and what they need first: a plugin installed, a folder or file opened, access to the machine or the account.

You will get an answer as soon as possible; during the beta this is a best effort, not a fixed time. A fix ships in a new pre-release.

## Supported versions

During the beta only the latest pre-release and the `main` branch receive fixes. Earlier pre-releases are not updated.

## What counts

A way past one of the boundaries the application keeps, for example:

- a plugin reaching what its grants do not allow, learning about another plugin, or running outside its sandbox;
- a stored file, a project file or a program's output that makes the application act beyond reading it;
- the application reaching files or starting programs beyond what [docs/architecture/security.md](docs/architecture/security.md) allows (it allows, for example, the files the person picks, Git's temporary copies and the person's own shell);
- the test-only automation channel or sample widgets present in a released executable, or a test hook that acts without a disposable test profile.

A problem that needs an attacker who already controls the person's account or machine is not a vulnerability of GeppIO, though a report that shows otherwise is welcome.
