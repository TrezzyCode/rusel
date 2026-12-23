# Security

Please report security problems in private: [open a report](https://github.com/TrezzyCode/rusel/security/advisories/new). Don't post them as a public issue. Only the newest version gets fixes.

Of special interest: a way to run a command or change a file without the user's OK, to read an API key, to get a false update installed, or to install a plugin that wasn't shown first.

What Rusel relies on:

- Claude Code asks before it changes files or runs commands, unless you allowed it. Rusel shows those questions and passes on your answer.
- Claude Code is downloaded from Anthropic, and its checksum is compared before it runs.
- Updates come only from this repository's releases, and their SHA-256 has to match the one GitHub shows.
- API keys are kept in the Windows Credential Manager. Rusel never reads the sign-in of your Claude account.

Problems in Claude Code itself go to [Anthropic](https://hackerone.com/4f1f16ba-10d3-4d09-9ecc-c721aad90f24/embedded_submissions/new).
