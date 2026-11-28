# Bowero

Bowero 的 Pipeline 将上游数据标准化为 DataRecord，并交付给应用选择的目的地。

## 来源与插件

**Source**

Pipeline 中负责从一个上游读取或接收数据的组件。

**Source Category**

按上游系统或接入方式划分的来源类别，例如邮箱、HTTP 推送和数据库。

**Source Type**

可配置的具体来源能力，例如 Gmail 或 NATS JetStream。多个 **Source Instance** 可以使用同一个类型。

**Source Instance**

Pipeline 中具名的一份 **Source Type** 配置，拥有独立的读取进度和记录标识范围。

**Source Plugin**

提供一个或多个 **Source Type** 的可分发扩展。

**Official Source**

由 Bowero 维护的 **Source Type**。它可以随 Runtime 提供，也可以作为 **Source Plugin** 分发。

**DataRecord Kind**

单条标准化记录的类别，用于区分事件、资源、快照和变更。
