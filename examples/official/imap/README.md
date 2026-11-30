# Bowero IMAP Source

Extract this official plugin for the same platform as Bowero Runtime. The Source connects to an IMAPS server, opens the configured mailbox read-only, and uses UID plus UIDVALIDITY for restart-safe synchronization.

Set the password through `${secret:BOWERO_IMAP_PASSWORD}`. The Source records stable message headers and decoded text. If a message has a `Message-ID`, it is used as the logical identity. A changed message body or header creates a new record version.

```bash
export BOWERO_IMAP_PASSWORD='password-from-your-secret-store'
bowero validate ./pipeline.yaml
bowero run ./pipeline.yaml --state-dir .state/imap
```
