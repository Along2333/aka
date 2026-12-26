# Roadmap · 项目方向

[UECA Frontier](docs/UECA-Frontier.md) describes the design. [Changelog](CHANGELOG.md) and [published packages](https://github.com/Along2333/aka/releases) track delivery. These questions guide evaluation without assigning release dates.

| Area | In source today | What still needs evidence |
| --- | --- | --- |
| Desktop | [Pet shell](aka-pet/) and Windows packaging | Clean upgrades with existing profiles on independent machines |
| Continuity | [Conversation](aka-core/src/conversation.rs) and [commitments](aka-core/src/commitments.rs) | Whether a later turn revises an outdated assumption across different models |
| Autonomy | [Choices](aka-core/src/life.rs) and [budgeting](aka-core/src/reading.rs) | How often a useful follow-up arrives without interrupting work, and at what cost |

现有实现与体验验证分开记录。后续关注独立环境升级、跨轮纠错和自主回访的打扰程度与成本。设计文档不代表已交付，本文不承诺新平台或发布日期。
