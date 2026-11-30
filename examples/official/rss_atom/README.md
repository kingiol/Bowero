# Bowero RSS and Atom Source

Extract this official plugin for the same platform as Bowero Runtime 0.1.0. Set `url` to an RSS 2.0 or Atom feed and run the Pipeline with a persistent state directory.

The Source polls the feed, uses the item ID or link as its stable identity, and creates a new record version when an item changes. It accepts optional bearer credentials through `${secret:RSS_TOKEN}`. Use HTTPS for remote feeds with credentials.

```bash
bowero validate ./pipeline.yaml
bowero run ./pipeline.yaml --state-dir .state/rss
```
