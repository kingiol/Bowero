# Bowero Gmail Source

Extract this official plugin for the same platform as Bowero Runtime 0.1.0.

Set BOWERO_GMAIL_ACCOUNT to the address of a dedicated test mailbox. Run the bundled authorization helper as shown below from the extracted directory.

```bash
python3 gmail_authorize.py /path/to/desktop-client.json "$BOWERO_GMAIL_ACCOUNT" gmail.credentials.json
```

```bash
bowero run /path/to/extracted-plugin/pipeline.yaml --state-dir .state/gmail
```

For an existing Pipeline, preserve its ID, Source instance name, upstream configuration, destinations and state directory when moving between built-in and plugin deployment. Stop the Pipeline and drain pending deliveries before switching.
