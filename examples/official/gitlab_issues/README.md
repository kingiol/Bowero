# Bowero GitLab Issues Source

Extract this official plugin for the same platform as Bowero Runtime 0.1.0.

Set `project` to a GitLab project path such as `group/project`. An optional project access token may use `${secret:BOWERO_GITLAB_TOKEN}`.

```bash
export BOWERO_GITLAB_TOKEN='project-token-from-your-secret-store'
bowero validate ./pipeline.yaml
bowero run ./pipeline.yaml --state-dir .state/gitlab
```

The Source reads issues from the GitLab REST API in pages and repeats safe reads after an interrupted run. Issue content changes create a new record version. Merge requests are not included because this Source reads the Issues endpoint.
