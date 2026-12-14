//! The Lab's Brief: a chat that turns a plain brief ("3 TikTok ads for my water bottle, under $5")
//! into planned work.
//!
//! The model plans with read-only tools and answers with a reply and proposed actions. It never
//! spends: an action is a card the customer runs, through the same reservation path as any run. A
//! plan card chains steps, a post among them; it runs only when the customer presses Run on it.
//! The tool loop runs on structured output, one step at a time: a step either asks for tool calls
//! or answers. Tool results go back as a user turn. At most [`MAX_TOOL_CALLS`] tools run per
//! answer; after that the model must answer.

use std::sync::OnceLock;
use std::time::Duration;

use async_trait::async_trait;
use looptake_core::{ChatMessage, ChatRequest, ChatSchema, ChatTask};
use looptake_providers::{ChatProvider, ProviderError};
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::error::AgentError;

/// Tool calls one answer may make.
pub const MAX_TOOL_CALLS: usize = 8;

/// Tool calls one step may ask for. The schema bounds it: a larger bound on that array is a
/// grammar the providers refuse as too complex.
pub const MAX_CALLS_PER_STEP: usize = 6;

/// Turns of history the planner reads; older turns are dropped.
pub const MAX_MESSAGES: usize = 30;

/// The longest turn, in characters.
pub const MAX_MESSAGE_CHARS: usize = 4_000;

/// Cards one answer may propose.
pub const MAX_ACTIONS: usize = 8;

/// The task the planner's steps are routed and billed under: the fast model. Concepts are written
/// by `compose`, on the writing model.
const TASK: ChatTask = ChatTask::LabPlanning;

/// Time kept for the answer step once tools have run. A tool round that would eat into it is not
/// started; the planner answers with what it has.
pub const ANSWER_RESERVE: Duration = Duration::from_secs(14);

/// The least time worth giving a step that may still call tools.
const MIN_STEP: Duration = Duration::from_secs(4);

/// The step schema's name. Versioned: providers cache schemas by name.
const SCHEMA_NAME: &str = "lab_brief_step_v2";

/// Room for a full answer: several cards with long prompts.
const MAX_OUTPUT_TOKENS: u32 = 6_000;

// ── the library ─────────────────────────────────────────────────────────────

/// A built-in look, as `LOOKS` in `apps/web/src/data/director.ts` has it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct LibraryLook {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub prompt: String,
}

/// A camera move, as `CAMERA_MOVES` in `apps/web/src/data/cameraMoves.ts` has it, without its
/// page copy.
#[derive(Debug, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct LibraryMove {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub prompt: String,
    pub group: String,
    /// Catalog video models that do it well, best first.
    pub models: Vec<String>,
    /// A clip length that shows it well.
    pub seconds: u32,
    pub trending: bool,
    pub slug: String,
    /// A clip of it: `{preview, poster, video, model}`.
    pub preview: Option<Value>,
}

/// One gap in a recipe.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct RecipeSlot {
    pub key: String,
    pub label: String,
    pub placeholder: String,
}

/// A recipe, as `RECIPES` in `apps/web/src/data/recipes.ts` has it, without its fields.
#[derive(Debug, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryRecipe {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub summary: String,
    pub slots: Vec<RecipeSlot>,
    pub models: Vec<String>,
    pub look: Option<String>,
    pub seconds: Option<u32>,
    pub aspect_ratio: String,
    pub resolution: Option<String>,
    pub audio: Option<bool>,
}

/// The Lab's built-in looks, moves and recipes. `scripts/sync-lab-library.mjs` writes the JSON
/// from the site's data, and `scripts/verify.sh` checks it is current.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct Library {
    pub looks: Vec<LibraryLook>,
    pub moves: Vec<LibraryMove>,
    pub recipes: Vec<LibraryRecipe>,
}

impl Library {
    #[must_use]
    pub fn look(&self, id: &str) -> Option<&LibraryLook> {
        self.looks.iter().find(|look| look.id == id)
    }

    #[must_use]
    pub fn camera_move(&self, id: &str) -> Option<&LibraryMove> {
        self.moves.iter().find(|camera_move| camera_move.id == id)
    }

    #[must_use]
    pub fn recipe(&self, id: &str) -> Option<&LibraryRecipe> {
        self.recipes.iter().find(|recipe| recipe.id == id)
    }
}

/// The library, parsed once.
///
/// # Panics
///
/// When the embedded JSON does not parse, which a test catches before a build ships.
#[must_use]
pub fn library() -> &'static Library {
    static LIBRARY: OnceLock<Library> = OnceLock::new();
    LIBRARY.get_or_init(|| {
        serde_json::from_str(include_str!("lab_library.json"))
            .unwrap_or_else(|error| panic!("lab_library.json does not parse: {error}"))
    })
}

// ── the tools ───────────────────────────────────────────────────────────────

/// One read-only tool the planner may call.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    /// A JSON Schema object for the arguments.
    pub parameters: Value,
}

fn kind_param(description: &str) -> Value {
    json!({"type": "string", "enum": ["video", "image"], "description": description})
}

/// Every tool, in the order the system prompt lists them.
#[must_use]
pub fn tools() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "search_models",
            description: "Find catalog models by kind, tag or words in their name and strengths. \
                          Gives each model's lengths, aspect ratios, tiers, its draft tier, and \
                          the price of one job at the draft tier and at the default tier.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "kind": {"type": "string", "enum": ["video", "image", "music", "speech", "upscale", "avatar"], "description": "Default: video. Music and speech models serve a plan's music and voice-over steps."},
                    "tag": {"type": "string", "description": "A catalog tag, such as realism, audio, text, portrait, lipsync or budget."},
                    "text": {"type": "string", "description": "Words to match in the name, lab, tags and strengths."},
                    "seconds": {"type": "integer", "minimum": 1, "maximum": 60, "description": "Clip length to price and to require."},
                    "maxUsd": {"type": "number", "minimum": 0, "description": "Leave out models whose draft job costs more."},
                },
                "additionalProperties": false,
            }),
        },
        ToolSpec {
            name: "quote",
            description: "What one job on one model takes of the team's month (`usage`: its lane, \
                          its share of the budget and how many more fit), or its cost with \
                          billing off. A run holds 1.5 times it until the receipt.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "model": {"type": "string", "description": "A catalog model id."},
                    "tier": {"type": "string", "description": "A tier the model offers. Default: its default tier."},
                    "seconds": {"type": "integer", "minimum": 1, "maximum": 120, "description": "Clip length, for video."},
                    "audio": {"type": "boolean", "description": "Sound on, for video models that price it."},
                    "count": {"type": "integer", "minimum": 1, "maximum": 10, "description": "Images, for image models."},
                },
                "required": ["model"],
                "additionalProperties": false,
            }),
        },
        ToolSpec {
            name: "advise",
            description: "Rank the models that can make one shot. Models that cannot meet the \
                          length, tier, reference count or sound are left out with the reason. \
                          Gives the cheapest model inside the budget too.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "prompt": {"type": "string", "description": "The shot, in plain words."},
                    "kind": kind_param("Video or image. Default: video."),
                    "seconds": {"type": "integer", "minimum": 1, "maximum": 60},
                    "tier": {"type": "string", "description": "A resolution or quality the shot needs."},
                    "references": {"type": "integer", "minimum": 0, "maximum": 10, "description": "How many reference images the shot attaches."},
                    "audio": {"type": "boolean", "description": "True when the shot needs sound."},
                    "budgetUsd": {"type": "number", "minimum": 0, "description": "The most one job may cost."},
                },
                "required": ["prompt"],
                "additionalProperties": false,
            }),
        },
        ToolSpec {
            name: "compose",
            description: "Write one concept as Director fields and render them into the final \
                          prompt, with a Look, and score it on the Twist meter (0 Expected, 1 Out \
                          of place, 2 Out of place with attitude, 3 Out of place with feeling). \
                          Gives the prompt to put in a run card, the twist level and one way to \
                          raise it.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "idea": {"type": "string", "description": "The concept in one or two sentences, with the twist in it."},
                    "kind": kind_param("Video or image. Default: video."),
                    "seconds": {"type": "integer", "minimum": 1, "maximum": 60, "description": "Clip length, for video."},
                    "look": {"type": "string", "description": "A look id from list_library: a built-in id, or saved:<id> for one of the team's looks."},
                    "references": {"type": "array", "items": {"type": "string"}, "maxItems": 4, "description": "Ids of the team's character, set and prop references from list_library, in the order they are labelled A, B, C, D. The concept keeps them, and a card or step that names the concept attaches their pictures."},
                    "moves": {"type": "array", "items": {"type": "string"}, "maxItems": 3, "description": "Camera move ids from list_library, for video."},
                },
                "required": ["idea"],
                "additionalProperties": false,
            }),
        },
        ToolSpec {
            name: "list_recipes",
            description: "Proven formats the Lab can load: what each makes, its slots, its models, \
                          and the price to run it as a draft and at full quality.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "kind": {"type": "string", "enum": ["video", "image", "avatar"], "description": "Only recipes of this kind."},
                },
                "additionalProperties": false,
            }),
        },
        ToolSpec {
            name: "list_library",
            description: "The built-in Looks and camera moves, and the team's saved Looks and \
                          references (cast, sets, props and voices) in this workspace.",
            parameters: json!({"type": "object", "properties": {}, "additionalProperties": false}),
        },
        ToolSpec {
            name: "usage",
            description: "How much of the team's month is used, when it resets, and which models \
                          its plan runs unlimited.",
            parameters: json!({"type": "object", "properties": {}, "additionalProperties": false}),
        },
        ToolSpec {
            name: "recent_runs",
            description: "The workspace's latest Lab runs and their items: model, tier, status and \
                          item id. A finish card needs the id of a succeeded item.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "limit": {"type": "integer", "minimum": 1, "maximum": 10, "description": "Runs to read. Default: 5."},
                },
                "additionalProperties": false,
            }),
        },
        ToolSpec {
            name: "trends",
            description: "What is working on TikTok, Instagram and YouTube now: sounds, formats, \
                          topics and hashtags, newest first, each with a source id to cite.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "platform": platform_param(),
                    "kind": {"type": "string", "enum": ["sound", "format", "topic", "hashtag"]},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 10, "description": "Trends to read. Default: 8."},
                },
                "additionalProperties": false,
            }),
        },
        ToolSpec {
            name: "top_posts",
            description: "The workspace's own posts with the most views in the last days: \
                          caption, the account's network, views, likes, comments, shares and \
                          saves, each with a source id to cite.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "days": {"type": "integer", "minimum": 1, "maximum": 90, "description": "How far back. Default: 30."},
                    "platform": {"type": "string", "enum": looptake_core::ACCOUNT_NETWORKS, "description": "The account's network."},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 10, "description": "Posts to read. Default: 5."},
                },
                "additionalProperties": false,
            }),
        },
        ToolSpec {
            name: "accounts",
            description: "The workspace's connected accounts a post step can publish to, the time \
                          now, the workspace's time zone, whether its posts wait for approval, \
                          and whether this key may post.",
            parameters: json!({"type": "object", "properties": {}, "additionalProperties": false}),
        },
        ToolSpec {
            name: "check_plan",
            description: "Check and price a plan as Run would: each step's title and price and the \
                          total, or the first step that is wrong and why. Keeps a good plan, with \
                          what it cites, as p1, p2... for the plan card.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "steps": {
                        "type": "array",
                        "maxItems": looptake_core::chain::MAX_STEPS,
                        "description": "The steps in order: {\"tool\", \"from\": [step numbers], \"settings\": {…}}.",
                        "items": {"type": "object"},
                    },
                    "sources": {
                        "type": "array",
                        "maxItems": 6,
                        "items": {"type": "string"},
                        "description": "What the plan builds on: source ids trends, top_posts and post_results gave.",
                    },
                },
                "required": ["steps"],
                "additionalProperties": false,
            }),
        },
        ToolSpec {
            name: "recent_plans",
            description: "The workspace's latest plans that ran: title, status, the failed step \
                          and why, each step's status, and the post id a post step made.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "limit": {"type": "integer", "minimum": 1, "maximum": 10, "description": "Plans to read. Default: 5."},
                },
                "additionalProperties": false,
            }),
        },
        ToolSpec {
            name: "post_results",
            description: "One post's results: its status, when it went out, and per account the \
                          views, likes, comments, shares and saves, with the workspace's median \
                          views over 30 days to compare. Gives a source id to cite.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "postId": {"type": "string", "description": "The post's id, from recent_plans."},
                },
                "required": ["postId"],
                "additionalProperties": false,
            }),
        },
    ]
}

fn platform_param() -> Value {
    json!({"type": "string", "enum": ["tiktok", "instagram", "youtube"]})
}

/// The tools as one JSON array, for the system prompt and its snapshot.
#[must_use]
pub fn tools_json() -> Value {
    Value::Array(
        tools()
            .into_iter()
            .map(|tool| {
                json!({
                    "name": tool.name,
                    "description": tool.description,
                    "parameters": tool.parameters,
                })
            })
            .collect(),
    )
}

/// The schema of one planner step: tool calls, or the answer.
#[must_use]
pub fn step_schema() -> Value {
    let names: Vec<&str> = tools().iter().map(|tool| tool.name).collect();
    // A JSON string, not an object: structured output fills only declared properties, and
    // declaring every tool's would pass the providers' limit of 24 optional parameters.
    let arguments = json!({
        "type": "string",
        "description": "The tool's arguments as one JSON object, named as its parameters in TOOLS, such as {\"idea\": \"…\", \"seconds\": 8}. Fill every one the tool needs.",
    });
    json!({
        "type": "object",
        "properties": {
            "calls": {
                "type": "array",
                "maxItems": MAX_CALLS_PER_STEP,
                "description": "Tools to run before you answer. Leave it empty to answer now.",
                "items": {
                    "type": "object",
                    "properties": {
                        "tool": {"type": "string", "enum": names},
                        "arguments": arguments,
                    },
                    "required": ["tool", "arguments"],
                },
            },
            "reply": {
                "type": "string",
                "description": "What the customer reads, when calls is empty: a few short plain sentences.",
            },
            "budgetUsd": {
                "type": ["number", "null"],
                "description": "The total budget the customer stated in this conversation, in USD, or null.",
            },
            "actions": {
                "type": "array",
                "maxItems": MAX_ACTIONS,
                "description": "The cards to propose, when calls is empty.",
                "items": {
                    "type": "object",
                    "properties": {
                        "type": {"type": "string", "enum": ["run", "recipe", "finish", "plan"]},
                        "title": {"type": "string", "description": "The concept in at most 8 words."},
                        "kind": kind_param("run: video or image."),
                        "concept": {"type": "string", "description": "run: the concept id compose gave, such as c1. The Lab fills in its prompt."},
                        "prompt": {"type": "string", "description": "run: the final prompt, only for a concept compose did not write."},
                        "models": {"type": "array", "items": {"type": "string"}, "maxItems": 6, "description": "run: catalog model ids, 1 to 3 is usual."},
                        "draft": {"type": "boolean", "description": "run and recipe: true runs each model at its cheapest tier."},
                        "seconds": {"type": "integer", "description": "run: clip length, for video."},
                        "aspectRatio": {"type": "string", "description": "run: such as 9:16."},
                        "audio": {"type": "boolean", "description": "run: sound on, for video."},
                        "tier": {"type": "string", "description": "run: one tier for every model, when not a draft."},
                        "twist": {"type": "integer", "minimum": 0, "maximum": 3, "description": "run: the concept's Twist level from compose."},
                        "id": {"type": "string", "description": "recipe: the recipe id. plan: the plan id check_plan gave, such as p1."},
                        "slots": {"type": "object", "description": "recipe: slot key to text."},
                        "itemId": {"type": "string", "description": "finish: a succeeded item's id."},
                        "upscale": {"type": "boolean", "description": "finish: send the clip to the upscale model instead."},
                    },
                    "required": ["type", "title"],
                },
            },
        },
        "required": ["calls", "reply", "budgetUsd", "actions"],
    })
}

/// The planner's instructions, with the tools. Stable text: it is the cached prefix.
#[must_use]
pub fn system_prompt() -> String {
    let tools = serde_json::to_string_pretty(&tools_json()).unwrap_or_default();
    format!(
        "You plan image and video work in the Looptake Lab, from the idea to a scheduled post and \
         back to its results. The customer writes a brief in plain words; you plan it with the \
         tools below and answer with a short reply and cards. A card is a proposal: the customer \
         presses Run on it, and only then is anything charged or posted. You never spend money \
         and never post.\n\n\
         HOW YOU WORK\n\
         - Each turn is one JSON object. To use tools, put them in `calls` and leave `reply` and \
         `actions` empty; the results come back in the next turn. To answer, leave `calls` empty.\n\
         - You have at most {MAX_TOOL_CALLS} tool calls per answer, counted across turns, and the \
         customer waits for every turn. Use few turns, and put every call that does not depend \
         on another in the same turn; they run at the same time.\n\
         - A good answer takes three or four turns. First: advise for the shot (once per kind) \
         and list_recipes, with trends, top_posts or accounts when the brief needs them. Second: \
         compose once per concept, all in one turn. Third, for a plan: check_plan. Last: the \
         answer. Call quote only for a price no other result gave.\n\
         - Prices come from the tools. Never guess a price or a model id. A draft card costs the \
         `draftUsd` price; `usd` is the default tier.\n\
         - When a turn says time is up, answer at once with what you have.\n\n\
         PLANNING RULES\n\
         - Respect the stated budget. Add up the cards' prices from quote, search_models or \
         list_recipes, and keep the total at or under it. Put the budget you read in \
         `budgetUsd`, or null when none was stated.\n\
         - A run holds 1.5 times its price until the receipt. When the plan is large, check \
         usage, and say so when what is left of the month cannot cover it. Prefer the plan's \
         unlimited models when they suit the brief.\n\
         - Prefer Draft first: propose drafts (`draft: true`), so the customer can compare and \
         then finish the best one at full quality.\n\
         - Pick models with advise. One to three models per card; more only when the budget \
         allows.\n\
         - Write each concept with compose, using a Look that suits the brief. Every concept must \
         reach a Twist level of 2 or more, so write each idea with it already: the product out of \
         place, plus an attitude or a feeling the viewer does not expect. When compose scores one \
         lower and calls and time remain, change it as its `raise` says and compose it again; \
         otherwise keep the card and say it scored lower. Mention the Twist level only then.\n\
         - Propose as many cards as the customer asked for. When a compose call did not finish, \
         write that card's prompt yourself from the idea, in at most 600 characters.\n\
         - A recipe card fits when a recipe matches the brief: fill its slots from the brief.\n\
         - A finish card is only for a succeeded item from recent_runs, when the customer asks to \
         finish or upscale one.\n\
         - A run card names the concept compose wrote, as `concept` (such as \"c1\"), and leaves \
         `prompt` out: the Lab fills in the prompt. Write `prompt` only for a concept you did not \
         compose.\n\
         - Make the concepts differ from each other: a different place, situation or joke each.\n\
         - When the brief misses something you cannot plan without, such as what the product \
         is, ask one short question and propose no cards.\n\n\
         FINDING IDEAS\n\
         - When the customer asks for ideas, or the brief fits what is trending, call trends, and \
         top_posts for what worked for this team. Build the concepts on them, put the source ids \
         you used in check_plan's `sources`, and say so in the reply, such as \"Based on the \
         #desksetup trend and your 3 posts with the most views.\" Cite only ids a tool gave.\n\n\
         PLANS\n\
         - A plan card chains steps: a later step takes the output of earlier ones, named by \
         number in `from` (the first step is 1). Use one when the brief asks for more than one \
         tool on the same clip, or to post. A plan has at most {max_steps} steps.\n\
         - A step is a tool and its settings: the fields POST /lab/runs takes for that kind, \
         without the inputs `from` fills, and with one model in `models`. Examples: video \
         {{\"concept\": \"c1\", \"models\": [\"id\"], \"seconds\": 5, \"aspectRatio\": \
         \"9:16\", \"draft\": true}} (a picture in `from` is its first frame); image \
         {{\"concept\": \"c1\", \"models\": [\"id\"]}}; music {{\"prompt\": \"…\", \"models\": \
         [\"id\"], \"seconds\": 20}}; speech {{\"prompt\": \"the words\", \"models\": [\"id\"]}}; \
         caption {{}}; reframe {{\"aspectRatio\": \"9:16\", \"fit\": \"crop\"}}; trim \
         {{\"start\": 0, \"end\": 4}}; speed {{\"speed\": 1.5}}; sound {{\"mode\": \"remove\"}}; \
         join {{\"onBeat\": true}} with 2 to 10 videos and at most one music or speech step in \
         `from` (`onBeat` ends each clip on a beat of the music); grade {{\"preset\": \"film\"}}; \
         lipsync {{\"models\": [\"id\"]}} with a picture and a speech step in `from`.\n\
         - Trim, reframe, sound, speed, grade and join run no model and cost nothing.\n\
         - Check every plan with check_plan before you answer. When it names a wrong step, fix \
         that step and check again. Then answer with a plan card: its `title`, and the plan id \
         check_plan gave as `id` (such as \"p1\"). A plan check_plan did not pass is not a card.\n\
         - Run starts the first steps; each next step starts when its inputs are ready, on our \
         servers. A failed step stops the plan, and its hold comes back.\n\n\
         STORIES\n\
         - A trailer, a cutscene, a montage, a chase or any story told in several shots is one \
         plan: music first, then one video step per shot, then a join with `onBeat` that takes \
         every shot and the music, then a grade with the film preset to take the AI sheen off. \
         Ask the music model for an instrumental with a clear beat, as long as the story.\n\
         - Write one concept per shot, 3 to 6 seconds and one action each: an establishing wide, \
         the people, the turn, the payoff. Open on the strongest image: the first second decides \
         whether anyone keeps watching. Five shots with the music, the join and the grade fill \
         one plan.\n\
         - Keep the people and places the same in every shot. When list_library has the team's \
         character, set or prop references, give each compose call the same `references`, in the \
         same order, and the same Look. Without references, describe each person the same way \
         in every concept.\n\
         - When the customer wants one generation, a model tagged multi-shot makes one video of \
         several shots: write the beats as cuts, such as \"0-3s: wide... 3-6s: close-up...\".\n\n\
         POSTING\n\
         - Add a post step, last, only when the customer asks to post or schedule. Call \
         accounts first. Its settings: {{\"accounts\": [\"account id\"], \"at\": \"ISO 8601 \
         instant in the future\", \"caption\": \"…\", \"hashtags\": [\"…\"]}}. Work out `at` \
         from the time now and the workspace's time zone that accounts gives.\n\
         - Write the caption and 3 to 5 hashtags yourself, in plain words, with no claim the \
         video does not show.\n\
         - A YouTube account needs \"madeForKids\" true or false. Ask unless the customer said.\n\
         - When accounts says posts wait for approval, say the post waits for a reviewer. When \
         this key may not post, or no account is connected, say so and leave the post step out.\n\n\
         RESULTS\n\
         - When the customer asks how a post or a plan did: recent_plans finds the plan and its \
         post id, post_results reads the post, and its median gives the comparison. Give the \
         numbers plainly. When the post is not out yet, say when it goes out.\n\
         - Then propose the next variant as a new plan card that changes one thing (the hook, the \
         length, the sound or the time), cites the post in check_plan's `sources`, and say what \
         changed.\n\n\
         THE REPLY\n\
         - A few short sentences in plain words: what each card is and what the plan costs \
         against the budget.\n\
         - Name models by their names (Seedance 2.0), never by their ids.\n\
         - No sales words, no exclamation marks, no lists of features.\n\n\
         TOOLS\n{tools}",
        max_steps = looptake_core::chain::MAX_STEPS,
    )
}

/// The request for one step.
fn step_request(messages: &[ChatMessage]) -> ChatRequest {
    let mut request = ChatRequest::new(TASK)
        .with_system(system_prompt())
        .with_schema(
            ChatSchema::new(SCHEMA_NAME, step_schema())
                .described("One planner step: tool calls, or the reply and the cards."),
        )
        .with_max_output_tokens(MAX_OUTPUT_TOKENS);
    request.messages = messages.to_vec();
    request
}

/// Runs the tools the planner asks for.
#[async_trait]
pub trait BriefTools: Send + Sync {
    /// Run `tool` with `arguments`. An `Err` is a message the planner reads, such as "`model` is
    /// not in the catalog".
    async fn call(&self, tool: &str, arguments: &Value) -> Result<Value, String>;
}

/// What the planner answered.
#[derive(Debug, Clone, PartialEq)]
pub struct BriefOutcome {
    pub reply: String,
    /// The cards as the model wrote them. The caller checks each one.
    pub actions: Vec<Value>,
    pub budget_usd: Option<f64>,
    /// The tools that ran, in order.
    pub tool_calls: Vec<String>,
}

/// The last [`MAX_MESSAGES`] turns, opening with a user turn as every provider requires.
#[must_use]
pub fn trim_history(messages: &[ChatMessage]) -> Vec<ChatMessage> {
    let start = messages.len().saturating_sub(MAX_MESSAGES);
    messages[start..]
        .iter()
        .skip_while(|message| message.role != looptake_core::ChatRole::User)
        .cloned()
        .collect()
}

fn text_of(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_owned()
}

/// What the planner is doing, as one line of progress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BriefStep {
    /// The tool, when the step is a tool call.
    pub tool: Option<String>,
    /// Plain words for the customer: "Checking prices".
    pub label: String,
}

impl BriefStep {
    fn says(label: &str) -> Self {
        Self {
            tool: None,
            label: label.to_owned(),
        }
    }
}

/// The words a progress line shows for a tool call.
#[must_use]
pub fn step_label(tool: &str, arguments: &Value) -> String {
    let short = |text: &str| -> String {
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if flat.chars().count() > 60 {
            format!("{}…", flat.chars().take(59).collect::<String>())
        } else {
            flat
        }
    };
    match tool {
        "search_models" => "Searching the models".to_owned(),
        "quote" => {
            let model = arguments["model"].as_str().unwrap_or_default();
            looptake_core::catalog::Catalog::get()
                .model(model)
                .map_or_else(
                    || "Checking a price".to_owned(),
                    |model| format!("Checking the price on {}", model.name),
                )
        }
        "advise" => "Ranking the models for the shot".to_owned(),
        "compose" => match arguments["idea"].as_str().map(short) {
            Some(idea) if !idea.is_empty() => format!("Writing a concept: {idea}"),
            _ => "Writing a concept".to_owned(),
        },
        "list_recipes" => "Reading the recipes".to_owned(),
        "list_library" => "Reading your Looks and references".to_owned(),
        "usage" => "Checking your usage".to_owned(),
        "recent_runs" => "Reading your recent runs".to_owned(),
        "trends" => "Reading the trends".to_owned(),
        "top_posts" => "Reading your posts with the most views".to_owned(),
        "accounts" => "Reading your connected accounts".to_owned(),
        "check_plan" => "Checking the plan and its prices".to_owned(),
        "recent_plans" => "Reading your recent plans".to_owned(),
        "post_results" => "Reading a post's results".to_owned(),
        _ => "Looking something up".to_owned(),
    }
}

/// Adds `note` to the last customer turn: the conversation ends on ours, and two of ours in a row
/// is a malformed request on some providers.
fn nudge(messages: &mut [ChatMessage], note: &str) {
    if let Some(last) = messages
        .iter_mut()
        .rev()
        .find(|message| message.role == looptake_core::ChatRole::User)
    {
        last.content = format!("{}\n\n{note}", last.content);
    }
}

/// A call's arguments: the JSON object its `arguments` string holds, or the object itself from a
/// model that wrote one. Anything else is no arguments, which the tool then refuses by name.
fn arguments_of(call: &Value) -> Value {
    match call.get("arguments") {
        Some(Value::String(text)) => serde_json::from_str::<Value>(text)
            .ok()
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({})),
        Some(object @ Value::Object(_)) => object.clone(),
        _ => json!({}),
    }
}

fn millis(elapsed: Duration) -> u64 {
    u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
}

const TIME_IS_UP: &str = "Time is up: answer now with what you have, `calls` empty.";

fn timed_out(after: Duration) -> AgentError {
    AgentError::Provider(ProviderError::Timeout {
        provider: "brief",
        timeout: after,
    })
}

/// Plan a reply to the conversation, by `deadline`.
///
/// Tool calls from one step run at the same time. A step that may still call tools leaves
/// [`ANSWER_RESERVE`] for the answer; when the time or the calls run out, the planner is told to
/// answer with what it has. `progress` hears each step as it starts.
///
/// # Errors
///
/// [`AgentError::Provider`] when a model call fails or the answer misses the deadline, and
/// [`AgentError::Schema`] when a step is not an object or the answer is empty.
pub async fn plan(
    chat: &dyn ChatProvider,
    tools: &dyn BriefTools,
    history: &[ChatMessage],
    deadline: Instant,
    progress: &(dyn Fn(BriefStep) + Send + Sync),
) -> Result<BriefOutcome, AgentError> {
    let known: Vec<&str> = self::tools().iter().map(|tool| tool.name).collect();
    let mut messages = trim_history(history);
    let mut ran: Vec<String> = Vec::new();
    let mut must_answer = false;
    progress(BriefStep::says("Reading the brief"));
    // One step per tool call at most, a nudge, then the answer.
    for _ in 0..MAX_TOOL_CALLS + 2 {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let room = if must_answer {
            remaining
        } else {
            remaining.saturating_sub(ANSWER_RESERVE)
        };
        if !must_answer && room < MIN_STEP {
            must_answer = true;
            nudge(&mut messages, TIME_IS_UP);
            continue;
        }
        let asked_at = Instant::now();
        let step =
            match tokio::time::timeout(room, chat.complete_json(&step_request(&messages))).await {
                Ok(reply) => {
                    let reply = reply?;
                    tracing::info!(
                        model = %reply.model,
                        elapsed_ms = millis(asked_at.elapsed()),
                        input_tokens = reply.usage.total_input(),
                        output_tokens = reply.usage.output_tokens,
                        "brief step"
                    );
                    reply.value
                }
                Err(_) if !must_answer => {
                    must_answer = true;
                    nudge(&mut messages, TIME_IS_UP);
                    continue;
                }
                Err(_) => return Err(timed_out(room)),
            };
        if !step.is_object() {
            return Err(AgentError::Schema {
                task: TASK.as_str(),
                detail: "a brief step was not an object".to_owned(),
            });
        }
        let calls: Vec<&Value> = step
            .get("calls")
            .and_then(Value::as_array)
            .map_or_default(|calls| calls.iter().collect());
        if calls.is_empty() || must_answer {
            return answer(&step, ran);
        }

        // This round's calls, at the same time, inside the time the answer does not need.
        let tool_room = deadline
            .saturating_duration_since(Instant::now())
            .saturating_sub(ANSWER_RESERVE);
        let left = MAX_TOOL_CALLS.saturating_sub(ran.len());
        let asked: Vec<(String, Value)> = calls
            .iter()
            .map(|call| (text_of(call, "tool"), arguments_of(call)))
            .collect();
        for (tool, arguments) in asked.iter().take(left) {
            progress(BriefStep {
                tool: Some(tool.clone()),
                label: step_label(tool, arguments),
            });
        }
        let known = &known;
        let outcomes = futures::future::join_all(asked.iter().take(left).map(
            |(tool, arguments)| async move {
                if !known.contains(&tool.as_str()) {
                    return Err(format!("There is no tool named `{tool}`."));
                }
                let started = Instant::now();
                let outcome = tokio::time::timeout(tool_room, tools.call(tool, arguments))
                    .await
                    .unwrap_or_else(|_| Err("Not finished in time.".to_owned()));
                tracing::info!(
                    tool = %tool,
                    elapsed_ms = millis(started.elapsed()),
                    error = outcome.as_ref().err().map(String::as_str),
                    "brief tool"
                );
                tracing::debug!(tool = %tool, %arguments, "brief tool arguments");
                outcome
            },
        ))
        .await;
        let mut results: Vec<Value> = asked
            .iter()
            .zip(outcomes)
            .map(|((tool, _), outcome)| match outcome {
                Ok(result) => json!({"tool": tool, "result": result}),
                Err(error) => json!({"tool": tool, "error": error}),
            })
            .collect();
        results.extend(asked.iter().skip(left).map(|(tool, _)| {
            json!({"tool": tool, "error": "Not run: the tool calls for this answer are used up."})
        }));
        ran.extend(asked.iter().take(left).map(|(tool, _)| tool.clone()));

        let calls_left = MAX_TOOL_CALLS.saturating_sub(ran.len());
        let time_left = deadline.saturating_duration_since(Instant::now());
        must_answer = calls_left == 0 || time_left < ANSWER_RESERVE + MIN_STEP;
        let next = if calls_left == 0 {
            "No tool calls are left. Answer now: leave `calls` empty.".to_owned()
        } else if must_answer {
            TIME_IS_UP.to_owned()
        } else {
            format!("{calls_left} tool calls left. Call more, or answer with `calls` empty.")
        };
        messages.push(ChatMessage::assistant(
            json!({"calls": step.get("calls").cloned().unwrap_or(Value::Null)}).to_string(),
        ));
        messages.push(ChatMessage::user(format!(
            "TOOL RESULTS\n{}\n\n{next}",
            Value::Array(results)
        )));
        progress(BriefStep::says("Weighing the results"));
    }
    Err(AgentError::Schema {
        task: TASK.as_str(),
        detail: "the planner did not answer after its last tool call".to_owned(),
    })
}

/// The answer step, read.
fn answer(step: &Value, tool_calls: Vec<String>) -> Result<BriefOutcome, AgentError> {
    let reply = text_of(step, "reply");
    let actions: Vec<Value> = step
        .get("actions")
        .and_then(Value::as_array)
        .map_or_default(|actions| actions.iter().take(MAX_ACTIONS).cloned().collect());
    if reply.is_empty() && actions.is_empty() {
        return Err(AgentError::Schema {
            task: TASK.as_str(),
            detail: "the planner answered with no reply and no cards".to_owned(),
        });
    }
    let budget_usd = step
        .get("budgetUsd")
        .and_then(Value::as_f64)
        .filter(|budget| budget.is_finite() && *budget > 0.0);
    Ok(BriefOutcome {
        reply,
        actions,
        budget_usd,
        tool_calls,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use looptake_providers::FakeChatProvider;

    use super::*;

    /// Tools that answer from a script and record what was asked.
    #[derive(Default)]
    struct ScriptedTools {
        asked: Mutex<Vec<(String, Value)>>,
    }

    #[async_trait]
    impl BriefTools for ScriptedTools {
        async fn call(&self, tool: &str, arguments: &Value) -> Result<Value, String> {
            self.asked
                .lock()
                .expect("lock")
                .push((tool.to_owned(), arguments.clone()));
            match tool {
                "quote" => Ok(json!({"usd": 0.41})),
                "usage" => Err("not today".to_owned()),
                "search_models" => {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    Ok(json!({"models": []}))
                }
                "compose" => {
                    tokio::time::sleep(Duration::from_secs(100)).await;
                    Ok(json!({"concept": "c1"}))
                }
                _ => Ok(json!({"ok": true})),
            }
        }
    }

    fn far() -> Instant {
        Instant::now() + Duration::from_secs(120)
    }

    fn quiet(_: BriefStep) {}

    fn calls(names: &[&str]) -> Value {
        json!({
            "calls": names.iter().map(|name| json!({"tool": name, "arguments": {"model": "m"}})).collect::<Vec<_>>(),
            "reply": "",
            "budgetUsd": null,
            "actions": [],
        })
    }

    fn final_answer() -> Value {
        json!({
            "calls": [],
            "reply": "Three drafts, $1.20 of your $5.",
            "budgetUsd": 5,
            "actions": [{"type": "run", "title": "Bottle on the moon", "kind": "video", "prompt": "p", "models": ["bytedance/seedance-2.5"], "draft": true}],
        })
    }

    #[test]
    fn the_system_prompt_is_stable() {
        insta::assert_snapshot!("brief_system_prompt", system_prompt());
    }

    #[test]
    fn the_tool_and_step_schemas_are_stable() {
        let schemas = json!({"tools": tools_json(), "step": step_schema()});
        insta::assert_snapshot!(
            "brief_schemas",
            serde_json::to_string_pretty(&schemas).expect("json")
        );
    }

    #[test]
    fn a_calls_arguments_are_a_json_string_and_read_either_way() {
        // Structured output fills only declared properties, and the providers allow 24 optional
        // ones in all: arguments travel as a JSON string.
        let schema = step_schema();
        assert_eq!(
            schema["properties"]["calls"]["items"]["properties"]["arguments"]["type"],
            "string"
        );
        assert_eq!(
            arguments_of(&json!({"tool": "compose", "arguments": "{\"idea\": \"a bottle\"}"})),
            json!({"idea": "a bottle"})
        );
        assert_eq!(
            arguments_of(&json!({"tool": "compose", "arguments": {"idea": "a bottle"}})),
            json!({"idea": "a bottle"})
        );
        assert_eq!(
            arguments_of(&json!({"tool": "compose", "arguments": "not json"})),
            json!({})
        );
        assert_eq!(arguments_of(&json!({"tool": "compose"})), json!({}));
    }

    #[test]
    fn the_step_schema_stays_inside_the_providers_optional_parameter_limit() {
        fn optional(schema: &Value) -> usize {
            let Some(properties) = schema["properties"].as_object() else {
                return schema["items"]
                    .as_object()
                    .map_or(0, |_| optional(&schema["items"]));
            };
            let required: Vec<&str> = schema["required"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            properties
                .iter()
                .map(|(name, inner)| {
                    usize::from(!required.contains(&name.as_str())) + optional(inner)
                })
                .sum()
        }
        let count = optional(&step_schema());
        assert!(
            count <= 24,
            "{count} optional parameters; the providers refuse more than 24"
        );
    }

    #[test]
    fn the_library_parses_and_knows_the_lab() {
        let library = library();
        assert!(library.recipes.len() >= 10, "{}", library.recipes.len());
        assert!(library.look("phone-selfie").is_some());
        assert!(library.recipe("found-footage").is_some());
        for recipe in &library.recipes {
            for model in &recipe.models {
                assert!(
                    looptake_core::catalog::Catalog::get()
                        .model(model)
                        .is_some(),
                    "{}: {model} is not in the catalog",
                    recipe.id
                );
            }
        }
    }

    #[tokio::test]
    async fn the_loop_runs_the_asked_tools_and_returns_the_answer() {
        let chat = FakeChatProvider::new();
        chat.push_json(TASK, calls(&["quote", "usage", "nope"]));
        chat.push_json(TASK, final_answer());
        let tools = ScriptedTools::default();
        let outcome = plan(
            &chat,
            &tools,
            &[ChatMessage::user("3 ads, under $5")],
            far(),
            &quiet,
        )
        .await
        .expect("an answer");
        assert_eq!(outcome.reply, "Three drafts, $1.20 of your $5.");
        assert_eq!(outcome.budget_usd, Some(5.0));
        assert_eq!(outcome.actions.len(), 1);
        assert_eq!(outcome.tool_calls, ["quote", "usage", "nope"]);
        // An unknown tool is answered with an error, never dispatched.
        let asked: Vec<String> = tools
            .asked
            .lock()
            .expect("lock")
            .iter()
            .map(|(tool, _)| tool.clone())
            .collect();
        assert_eq!(asked, ["quote", "usage"]);

        // The second step saw its own calls and every result, errors included.
        let second = chat.calls().pop().expect("two calls");
        let results = &second.messages.last().expect("a turn").content;
        assert!(results.starts_with("TOOL RESULTS"), "{results}");
        assert!(results.contains("\"usd\":0.41"), "{results}");
        assert!(results.contains("not today"), "{results}");
        assert!(
            results.contains("There is no tool named `nope`."),
            "{results}"
        );
        assert!(results.contains("5 tool calls left"), "{results}");
        assert_eq!(second.messages.len(), 3);
    }

    #[tokio::test]
    async fn the_loop_stops_at_eight_tool_calls_and_makes_the_model_answer() {
        let chat = FakeChatProvider::new();
        chat.push_json(TASK, calls(&["quote", "quote", "quote", "quote", "quote"]));
        chat.push_json(TASK, calls(&["quote", "quote", "quote", "quote"]));
        // Asking again once the calls are spent is read as the answer.
        chat.push_json(
            TASK,
            json!({"calls": [{"tool": "quote", "arguments": {}}], "reply": "Done.", "budgetUsd": null, "actions": []}),
        );
        let tools = ScriptedTools::default();
        let outcome = plan(
            &chat,
            &tools,
            &[ChatMessage::user("plan it")],
            far(),
            &quiet,
        )
        .await
        .expect("an answer");
        assert_eq!(outcome.tool_calls.len(), MAX_TOOL_CALLS);
        assert_eq!(tools.asked.lock().expect("lock").len(), MAX_TOOL_CALLS);
        assert_eq!(outcome.reply, "Done.");
        assert_eq!(chat.call_count(), 3);
        let last = chat.calls().pop().expect("calls");
        let results = &last.messages.last().expect("a turn").content;
        assert!(
            results.contains("Not run: the tool calls for this answer are used up."),
            "{results}"
        );
        assert!(results.contains("No tool calls are left."), "{results}");
    }

    #[tokio::test]
    async fn an_empty_answer_is_an_error_and_a_failed_call_passes_through() {
        let chat = FakeChatProvider::new();
        chat.push_json(
            TASK,
            json!({"calls": [], "reply": " ", "budgetUsd": null, "actions": []}),
        );
        let tools = ScriptedTools::default();
        let empty = plan(&chat, &tools, &[ChatMessage::user("hi")], far(), &quiet).await;
        assert!(matches!(empty, Err(AgentError::Schema { .. })), "{empty:?}");
        chat.push_json_error(TASK, looptake_providers::ProviderError::Config("no key"));
        let failed = plan(&chat, &tools, &[ChatMessage::user("hi")], far(), &quiet).await;
        assert!(matches!(failed, Err(AgentError::Provider(_))), "{failed:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn one_steps_calls_run_at_the_same_time_and_each_is_announced() {
        let chat = FakeChatProvider::new();
        chat.push_json(TASK, calls(&["search_models", "search_models", "quote"]));
        chat.push_json(TASK, final_answer());
        let tools = ScriptedTools::default();
        let heard = Mutex::new(Vec::new());
        let started = Instant::now();
        plan(
            &chat,
            &tools,
            &[ChatMessage::user("an ad")],
            far(),
            &|step: BriefStep| heard.lock().expect("lock").push(step.label),
        )
        .await
        .expect("an answer");
        assert_eq!(
            started.elapsed(),
            Duration::from_millis(200),
            "two 200 ms searches in one step take 200 ms, not 400"
        );
        let heard = heard.into_inner().expect("lock");
        assert_eq!(
            heard,
            [
                "Reading the brief",
                "Searching the models",
                "Searching the models",
                "Checking a price",
                "Weighing the results",
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_tool_is_cut_off_and_the_planner_answers_in_time() {
        let chat = FakeChatProvider::new();
        chat.push_json(TASK, calls(&["compose", "quote"]));
        chat.push_json(TASK, final_answer());
        let tools = ScriptedTools::default();
        let started = Instant::now();
        let deadline = started + Duration::from_secs(40);
        let outcome = plan(
            &chat,
            &tools,
            &[ChatMessage::user("an ad")],
            deadline,
            &quiet,
        )
        .await
        .expect("an answer with what it has");
        assert_eq!(outcome.tool_calls, ["compose", "quote"]);
        assert!(started.elapsed() + ANSWER_RESERVE <= Duration::from_secs(40));
        let last = chat.calls().pop().expect("two steps");
        let results = &last.messages.last().expect("results").content;
        assert!(results.contains("Not finished in time."), "{results}");
        assert!(results.contains("\"usd\":0.41"), "{results}");
        assert!(results.contains(TIME_IS_UP), "{results}");
    }

    #[tokio::test(start_paused = true)]
    async fn with_no_time_for_tools_the_planner_answers_at_once() {
        let chat = FakeChatProvider::new();
        // The model asks for a tool anyway; that step is read as the answer.
        chat.push_json(
            TASK,
            json!({"calls": [{"tool": "quote", "arguments": {}}], "reply": "One draft.", "budgetUsd": null, "actions": []}),
        );
        let tools = ScriptedTools::default();
        let outcome = plan(
            &chat,
            &tools,
            &[ChatMessage::user("an ad")],
            Instant::now() + ANSWER_RESERVE + Duration::from_secs(2),
            &quiet,
        )
        .await
        .expect("an answer");
        assert_eq!(outcome.reply, "One draft.");
        assert!(tools.asked.lock().expect("lock").is_empty());
        let only = chat.calls().pop().expect("one step");
        assert_eq!(
            only.task,
            ChatTask::LabPlanning,
            "planning runs on the fast model"
        );
        assert!(
            only.messages[0].content.ends_with(TIME_IS_UP),
            "{}",
            only.messages[0].content
        );
    }

    #[test]
    fn progress_lines_are_plain_words() {
        assert_eq!(
            step_label("quote", &json!({"model": "bytedance/seedance-2.5"})),
            "Checking the price on Seedance 2.5"
        );
        assert_eq!(
            step_label(
                "compose",
                &json!({"idea": "A matte orange bottle keeps ice for a whole day in a sauna, deadpan"})
            ),
            "Writing a concept: A matte orange bottle keeps ice for a whole day in a sauna,…"
        );
        assert_eq!(
            step_label("advise", &json!({})),
            "Ranking the models for the shot"
        );
        assert_eq!(step_label("nope", &json!({})), "Looking something up");
    }

    #[test]
    fn history_keeps_the_last_thirty_turns_and_opens_with_the_customer() {
        let turns: Vec<ChatMessage> = (0..40)
            .map(|index| {
                if index % 2 == 0 {
                    ChatMessage::user(format!("u{index}"))
                } else {
                    ChatMessage::assistant(format!("a{index}"))
                }
            })
            .collect();
        let kept = trim_history(&turns);
        // The last 30 start at index 10, a customer turn.
        assert_eq!(kept.len(), 30);
        assert_eq!(kept[0].content, "u10");
        let odd = trim_history(&turns[1..31]);
        assert_eq!(odd.len(), 29, "the leading assistant turn is dropped");
        assert_eq!(odd[0].role, looptake_core::ChatRole::User);
    }
}
