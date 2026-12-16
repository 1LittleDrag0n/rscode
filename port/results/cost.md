# Port cost by model

The port was written by AI agents in 1,997 sessions, coordinators and their subagents, from 2026-11-23 to 2026-12-11: 145,096 model calls, 18.7 billion tokens.

| Model | Calls | Input | Cache read | Cache write | Output | Cost |
|---|---:|---:|---:|---:|---:|---:|
| Claude Opus 5.5 | 135,350 | 0.27 M | 17,009 M | 1,034 M | 68.6 M | $10,055 |
| Claude Mythos 5.2 | 2,159 | 0.0046 M | 192.4 M | 14.4 M | 2.4 M | $310 |
| Claude Fable 5.2 | 227 | 0.0005 M | 49.7 M | 2.4 M | 0.2 M | $42 |
| Claude Haiku 5.5 | 5,793 | 89.0 M | 48.7 M | 14.9 M | 10.1 M | $25 |
| GPT-6 Luna | 1,567 | 5.4 M | 126.1 M | 0 | 0.7 M | $2 |
| **All** | **145,096** | **95 M** | **17,426 M** | **1,066 M** | **81.8 M** | **$10,434** |

Counted from the agent session logs, each call once; cost at OpenRouter list prices per token type, long-prompt tiers and 1-hour cache writes included. Prompt caching does most of the saving: the 17.4 billion cache-read tokens cost $3,452, at full input price they would cost $70,000.
