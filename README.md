# Secret Scanner

![Logo](.github/logo.svg)

A scanner that finds leaked tokens and keys in the files and the commits of a [Vite+](https://viteplus.dev) repository. It runs as a task of `vite.config.ts` with its rules in the same file, and its engine runs natively, so one `vp run verify` blocks a push that adds a secret.

The rules come as plugins. A plugin ships the rule set of [Betterleaks](https://betterleaks.com) (the rule format that [gitleaks](https://gitleaks.io) users know), or your own rules for in-house token formats, and the repository chooses which ones report.

Two packages are published to npm: [`@r_masseater/h56m`](libs/h56m), the scanner, and [`@r_masseater/h56m-rules`](libs/h56m-rules), the rules of Betterleaks. Their READMEs say how to use them.

## License

[AGPL-3.0](LICENSE) for the repository. Each published package carries its own `LICENSE` and the notices of the upstream data it ships.
