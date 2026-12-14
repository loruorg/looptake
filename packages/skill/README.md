# @looptake/skill

The Looptake agent skill: instructions that teach a Claude agent to drive the Looptake REST API v1 —
generate short-form video from a brand's website, schedule and auto-post it through ViceVox to
TikTok, Instagram, YouTube and other networks, run AI influencers and month-long automations, and
read the performance back.

```
packages/skill/
├── SKILL.md                the entry point. Frontmatter + the things the endpoint list does not say.
├── reference/
│   ├── api.md              every endpoint: fields, curl, responses. GENERATED.
│   ├── workflows.md        four workflows end to end.
│   └── errors.md           every error type, plus the two polling flows.
└── scripts/
    └── build-reference.mjs regenerates api.md and the generated regions of the other two.
```

Only `SKILL.md` is loaded up front. The agent opens a reference file when it needs one — that is
the point of the split, and it is why `SKILL.md` stays short.

## Install

A skill is a directory. Installing it is copying that directory somewhere the agent looks, under
the name in the frontmatter (`looptake`).

### Claude Code — for one project

```bash
mkdir -p .claude/skills
cp -R path/to/looptake/packages/skill .claude/skills/looptake
```

Commit it, and everyone on the repository has it. Working inside the Looptake repository itself, a
symlink keeps the two copies from drifting:

```bash
mkdir -p .claude/skills
ln -s ../../packages/skill .claude/skills/looptake
```

### Claude Code — for every project on this machine

```bash
mkdir -p ~/.claude/skills
cp -R path/to/looptake/packages/skill ~/.claude/skills/looptake
```

### Other agent runtimes

Anything that loads skills from a directory takes the same tree: point it at a copy of
`packages/skill`, keeping `SKILL.md` at the root and `reference/` beside it. The relative links
inside the instructions (`reference/api.md`) assume that layout. Where a runtime wants an archive,
zip the directory with `SKILL.md` at the top level:

```bash
cd packages/skill && zip -r ../looptake-skill.zip . -x 'scripts/*'
```

`scripts/` is excluded there on purpose: it is a build tool for this repository, not part of what
the agent reads.

## Use

Set the key in the environment of whatever the agent runs commands in. The skill never contains a
key and never asks the agent to write one down:

```bash
export LOOPTAKE_API_KEY=lt_test_…   # lt_live_… when you mean it
```

Then ask for the work in ordinary language — "turn northwind.example into a week of TikToks",
"schedule a month of Reels", "which posts actually drove signups" — and the description in the
frontmatter is what puts the skill in front of the model.

Start with an `lt_test_` key. Same surface, nothing reaches ViceVox. The skill also defaults to
Looptake drafts (`schedule: "draft"`), so the first real run waits for a human to release it
rather than going on the internet.

## Regenerating the reference

`reference/api.md` and the marked regions inside `SKILL.md` and `reference/errors.md` are generated
from `apps/web/src/data/api-spec.ts` — the same registry that produces the public developer
reference, `openapi/v1.json` and `llms.txt`. Hand-editing them is pointless: the next run wins.

```bash
node scripts/build-reference.mjs          # write
node scripts/build-reference.mjs --check  # exit 1 if stale, for CI
```

Requires Node 22.18+ or 24+, where TypeScript type stripping is on by default. No build step, no
dependencies: the registry is imported as source.

Add the `--check` form to CI next to the other postbuild checks. An endpoint that changes without
this skill changing is an instruction file that confidently tells an agent to call a field that no
longer exists, and nothing else in the build will notice.

## Editing

- Everything outside a `<!-- generated:… -->` region is yours. Everything inside is not.
- Keep `SKILL.md` short. It is loaded into context on every match, so a line that does not change
  what the agent does is a line that costs on every conversation. Detail belongs in `reference/`.
- The frontmatter `description` is what the model matches against when deciding whether to load the
  skill. It has to name the triggers concretely — TikTok, Reels, Shorts, UGC, AI influencer,
  content calendar, auto-posting, Looptake — because a vague description means a skill that never
  loads.
