/**
 * The Brief: a chat at the top of the Lab that turns a plain brief into priced cards. The planner
 * never spends; a card runs only when Run is pressed, through the same run path as the Run bar. A
 * plan card runs as a chain on the server instead (`BriefPlan`).
 * The conversation is kept in sessionStorage per workspace, so a reload keeps it and a new tab
 * starts clean.
 */
import { useEffect, useId, useRef, useState } from 'react';
import type { KeyboardEvent } from 'react';
import { RECIPES } from '../../../data/recipes';
import { formatCost } from '../../../lib/cost';
import {
  BRIEF_EXAMPLES,
  BRIEF_MAX_CHARS,
  briefHistory,
  briefTotal,
  briefTranscript,
  toBriefAction,
} from '../../../lib/director';
import type { BriefAction, BriefCardAction, BriefRecipeAction, BriefRunAction, BriefTurn } from '../../../lib/director';
import { ApiError } from '../../../lib/api';
import { toChain } from '../../../lib/chain';
import { labErrorMessage, planBriefStream } from '../../../lib/lab';
import BriefPlan from './BriefPlan';
import type { CardStatus, PlanState } from './BriefPlan';
import { MODELS_BY_ID, localKey } from './shared';

/** A card as kept. `chain` and `runKey` belong to plans and stay null on the other cards. */
interface Card extends PlanState {
  readonly key: string;
  readonly action: BriefCardAction;
}

interface Message {
  readonly key: string;
  readonly role: 'user' | 'assistant';
  readonly text: string;
  readonly cards: readonly Card[];
}

interface Stored {
  readonly messages: readonly Message[];
  readonly budgetUsd: number | null;
}

interface Props {
  /** The workspace the Lab works in; `null` is the key's default. */
  readonly workspaceId: string | null;
  /** Start the card's work. Resolves to an error message, or null once it is started. */
  readonly onRun: (action: BriefAction) => Promise<string | null>;
  /** Load a run or recipe card into the Director and the model picker. */
  readonly onEdit: (action: BriefRunAction | BriefRecipeAction) => void;
  /** A request to put in the box on first render, for example from a Trends link. Not sent. */
  readonly initialInput?: string | null;
}

const STORAGE_PREFIX = 'looptake.lab.brief:';

function storageKey(workspaceId: string | null): string {
  return `${STORAGE_PREFIX}${workspaceId ?? 'default'}`;
}

function load(workspaceId: string | null): Stored {
  try {
    const raw = window.sessionStorage.getItem(storageKey(workspaceId));
    if (!raw) return { messages: [], budgetUsd: null };
    const parsed = JSON.parse(raw) as { messages?: unknown; budgetUsd?: unknown };
    const stored: unknown[] = Array.isArray(parsed.messages) ? parsed.messages : [];
    const messages = stored.flatMap((entry): Message[] => {
      const message = entry as Partial<Message> | null;
      if (!message || (message.role !== 'user' && message.role !== 'assistant') || typeof message.text !== 'string') return [];
      const cards = (Array.isArray(message.cards) ? message.cards : []).flatMap((card: Partial<Card>): Card[] => {
        const action = toBriefAction(card.action);
        if (action === null || typeof card.key !== 'string') return [];
        const plan = action.type === 'plan';
        const chain = plan ? toChain(card.chain) : null;
        // A card that was starting when the page went away reads as proposed, never as running. A
        // plan reads as ran only with its chain; its kept key makes the next Run replay a lost start.
        const ran = card.status === 'ran' && (!plan || chain !== null);
        const status: CardStatus = ran || card.status === 'dismissed' ? card.status : 'proposed';
        const runKey = plan && typeof card.runKey === 'string' ? card.runKey : null;
        return [{ key: card.key, action, status, error: null, chain, runKey }];
      });
      return [{ key: typeof message.key === 'string' ? message.key : localKey('turn'), role: message.role, text: message.text, cards }];
    });
    return { messages, budgetUsd: typeof parsed.budgetUsd === 'number' ? parsed.budgetUsd : null };
  } catch {
    return { messages: [], budgetUsd: null };
  }
}

function save(workspaceId: string | null, stored: Stored) {
  try {
    if (stored.messages.length === 0) window.sessionStorage.removeItem(storageKey(workspaceId));
    else window.sessionStorage.setItem(storageKey(workspaceId), JSON.stringify(stored));
  } catch {
    // Storage full or blocked: the conversation still works for this page.
  }
}

function modelName(id: string): string {
  return MODELS_BY_ID.get(id)?.name ?? id;
}

const TWIST_WORDS = ['Expected', 'Out of place', 'Out of place, with attitude', 'Out of place, with feeling'];

function kindWord(action: BriefAction): string {
  if (action.type === 'finish') return action.upscale ? 'Upscale' : 'Finish';
  const kind = action.kind === 'image' ? 'Image' : action.kind === 'avatar' ? 'Presenter' : 'Video';
  return `${kind} · ${action.draft ? 'Draft' : 'Full quality'}`;
}

export default function Brief({ workspaceId, onRun, onEdit, initialInput = null }: Props) {
  const ids = useId();
  const [messages, setMessages] = useState<readonly Message[]>([]);
  const [budgetUsd, setBudgetUsd] = useState<number | null>(null);
  const [loadedFor, setLoadedFor] = useState<string | null | undefined>(undefined);
  const [input, setInput] = useState(initialInput ?? '');
  const [sending, setSending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  /** What the planner has done so far in this turn, in order. */
  const [steps, setSteps] = useState<readonly string[]>([]);
  const [open, setOpen] = useState(true);
  const abort = useRef<AbortController | null>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const log = useRef<HTMLOListElement>(null);

  // Read the workspace's conversation once the workspace is known, and again when it changes.
  useEffect(() => {
    const stored = load(workspaceId);
    setMessages(stored.messages);
    setBudgetUsd(stored.budgetUsd);
    setLoadedFor(workspaceId);
    return () => abort.current?.abort();
  }, [workspaceId]);

  useEffect(() => {
    if (loadedFor === workspaceId) save(workspaceId, { messages, budgetUsd });
  }, [messages, budgetUsd, workspaceId, loadedFor]);

  // A request that came with the link waits in the box, ready to send or change.
  useEffect(() => {
    if (initialInput) field.current?.focus();
  }, [initialInput]);

  useEffect(() => {
    const list = log.current;
    if (list) list.scrollTop = list.scrollHeight;
  }, [messages.length, sending]);

  const cards = messages.flatMap((message) => message.cards);
  const total = briefTotal(cards.map((card) => ({ action: card.action, dismissed: card.status === 'dismissed' })));
  const over = budgetUsd !== null && total > budgetUsd + 1e-9;

  async function send(text: string) {
    const content = text.trim().slice(0, BRIEF_MAX_CHARS);
    if (content === '' || sending) return;
    const asked: Message = { key: localKey('ask'), role: 'user', text: content, cards: [] };
    const next = [...messages, asked];
    const turns: BriefTurn[] = briefHistory(
      next.map((message) => ({
        role: message.role,
        content: message.role === 'assistant' ? briefTranscript(message.text, message.cards) : message.text,
      })),
    );
    setMessages(next);
    setInput('');
    setError(null);
    setSteps([]);
    setSending(true);
    abort.current?.abort();
    const controller = new AbortController();
    abort.current = controller;
    try {
      const answer = await planBriefStream(
        turns,
        workspaceId,
        (label) => setSteps((previous) => [...previous, label]),
        controller.signal,
      );
      const reply: Message = {
        key: localKey('reply'),
        role: 'assistant',
        text: answer.reply || 'Here is a plan.',
        cards: answer.actions.map((action) => ({ key: localKey('card'), action, status: 'proposed', error: null, chain: null, runKey: null })),
      };
      setMessages((previous) => [...previous, reply]);
      if (answer.budgetUsd !== null) setBudgetUsd(answer.budgetUsd);
    } catch (failure) {
      if (failure instanceof DOMException && failure.name === 'AbortError') return;
      // The turn goes back in the box, so trying again is one key.
      setMessages((previous) => previous.filter((message) => message.key !== asked.key));
      setInput(content);
      // A plan that stopped mid-stream says why in its own words.
      setError(failure instanceof ApiError && failure.status === 503 ? failure.message : labErrorMessage(failure));
    } finally {
      if (abort.current === controller) setSending(false);
    }
  }

  function onKey(event: KeyboardEvent<HTMLTextAreaElement>) {
    if (event.key !== 'Enter' || event.shiftKey || event.nativeEvent.isComposing) return;
    // ⌘/Ctrl+Enter belongs to the Run bar.
    if (event.metaKey || event.ctrlKey) return;
    event.preventDefault();
    void send(input);
  }

  function patchCard(key: string, patch: Partial<Card>) {
    setMessages((previous) =>
      previous.map((message) => ({
        ...message,
        cards: message.cards.map((card) => (card.key === key ? { ...card, ...patch } : card)),
      })),
    );
  }

  async function run(card: Card, action: BriefAction) {
    if (card.status === 'running') return;
    patchCard(card.key, { status: 'running', error: null });
    const failure = await onRun(action);
    patchCard(card.key, failure === null ? { status: 'ran', error: null } : { status: 'proposed', error: failure });
  }

  function clear() {
    abort.current?.abort();
    setSending(false);
    setMessages([]);
    setBudgetUsd(null);
    setError(null);
  }

  function pickExample(example: string) {
    setInput(example);
    field.current?.focus();
  }

  return (
    <section className="lt-panel lt-lab-panel lt-lab-brief" aria-labelledby={`${ids}-head`}>
      <div className="lt-lab-brief-head">
        <div>
          <h2 id={`${ids}-head`}>Brief</h2>
          <p className="lt-faint">Say what you need. The planner proposes priced cards; nothing runs until you press Run.</p>
        </div>
        <div className="lt-lab-brief-tools">
          {messages.length > 0 && (
            <button type="button" className="lt-lab-link lt-label" onClick={clear}>
              Clear
            </button>
          )}
          <button
            type="button"
            className="lt-btn lt-btn-ghost lt-btn-sm"
            aria-expanded={open}
            aria-controls={`${ids}-body`}
            onClick={() => setOpen((value) => !value)}
          >
            {open ? 'Hide' : 'Show'}
          </button>
        </div>
      </div>

      <div id={`${ids}-body`} className="lt-lab-brief-body" hidden={!open}>
        {cards.length > 0 && (
          <p className="lt-lab-brief-total" data-over={over} role="status">
            Proposed <span className="lt-num">{formatCost(total)}</span>
            {budgetUsd !== null ? (
              <>
                {' '}
                of your <span className="lt-num">{formatCost(budgetUsd)}</span> budget
                {over ? ', over it' : ''}
              </>
            ) : null}
            . Runs hold 1.5 times this and are billed at their final price.
          </p>
        )}

        {messages.length === 0 ? (
          <div className="lt-lab-brief-empty">
            <p className="lt-label">Try one</p>
            <ul>
              {BRIEF_EXAMPLES.map((example) => (
                <li key={example}>
                  <button type="button" className="lt-lab-brief-example" onClick={() => pickExample(example)}>
                    {example}
                  </button>
                </li>
              ))}
            </ul>
          </div>
        ) : (
          <ol className="lt-lab-brief-log" ref={log} aria-live="polite" aria-busy={sending}>
            {messages.map((message) => (
              <li key={message.key} className="lt-lab-brief-turn" data-role={message.role}>
                <p className="lt-lab-brief-text">{message.text}</p>
                {message.cards.length > 0 && (
                  <ul className="lt-lab-brief-cards">
                    {message.cards.map((card) => {
                      const { action } = card;
                      return action.type === 'plan' ? (
                        <BriefPlan key={card.key} plan={action} state={card} workspaceId={workspaceId} onChange={(patch) => patchCard(card.key, patch)} />
                      ) : (
                        <BriefCard key={card.key} card={card} action={action} onRun={() => void run(card, action)} onEdit={onEdit} onDismiss={() => patchCard(card.key, { status: 'dismissed' })} />
                      );
                    })}
                  </ul>
                )}
              </li>
            ))}
            {sending && (
              <li className="lt-lab-brief-turn" data-role="assistant">
                <p className="lt-lab-brief-text lt-faint">Planning. It takes about a minute.</p>
                {steps.length > 0 && (
                  <ol className="lt-lab-brief-steps" aria-label="What the planner has done">
                    {steps.map((step, index) => (
                      <li key={`${index}-${step}`} data-now={index === steps.length - 1}>
                        {step}
                      </li>
                    ))}
                  </ol>
                )}
              </li>
            )}
          </ol>
        )}

        <form
          className="lt-lab-brief-form"
          onSubmit={(event) => {
            event.preventDefault();
            void send(input);
          }}
        >
          <label className="lt-sr-only" htmlFor={`${ids}-input`}>
            Your brief
          </label>
          <textarea
            id={`${ids}-input`}
            ref={field}
            className="lt-input lt-lab-brief-input"
            rows={2}
            maxLength={BRIEF_MAX_CHARS}
            placeholder="3 TikTok ads for my product, realistic, under $5 total"
            value={input}
            onChange={(event) => setInput(event.target.value)}
            onKeyDown={onKey}
            aria-describedby={`${ids}-hint`}
          />
          <button type="submit" className="lt-btn lt-btn-sm" disabled={sending || input.trim() === ''}>
            {sending ? 'Planning…' : 'Send'}
          </button>
          <p id={`${ids}-hint`} className="lt-lab-brief-hint lt-faint">
            Enter sends. Shift+Enter adds a line. Each reply uses a little of the plan.
          </p>
        </form>
        {error && (
          <p className="lt-lab-runbar-error" role="alert">
            {error}
          </p>
        )}
      </div>
    </section>
  );
}

interface CardProps {
  readonly card: Card;
  readonly action: BriefAction;
  readonly onRun: () => void;
  readonly onEdit: (action: BriefRunAction | BriefRecipeAction) => void;
  readonly onDismiss: () => void;
}

function BriefCard({ card, action, onRun, onEdit, onDismiss }: CardProps) {
  const { status } = card;
  const dismissed = status === 'dismissed';
  const recipe = action.type === 'recipe' ? RECIPES.find((entry) => entry.id === action.id) : undefined;
  const models = action.type === 'finish' ? [action.model].filter(Boolean) : action.models;

  return (
    <li className="lt-lab-brief-card" data-status={status}>
      <div className="lt-lab-brief-card-head">
        <strong>{action.title}</strong>
        <span className="lt-num lt-lab-brief-price">{formatCost(action.estimateUsd)}</span>
      </div>
      <p className="lt-label lt-faint">
        {kindWord(action)}
        {action.type === 'run' && action.twist !== null && action.twist >= 0 && action.twist <= 3
          ? ` · Twist ${action.twist}: ${TWIST_WORDS[action.twist]}`
          : ''}
        {action.type === 'run' && action.seconds !== null ? ` · ${action.seconds} s` : ''}
        {action.type === 'run' && action.aspectRatio !== null ? ` · ${action.aspectRatio}` : ''}
      </p>
      {action.type === 'run' && <p className="lt-lab-brief-prompt">{action.prompt}</p>}
      {action.type === 'recipe' && (
        <p className="lt-lab-brief-prompt">
          Recipe: {recipe?.name ?? action.name}
          {Object.entries(action.slots).map(([key, value]) => (
            <span key={key}>
              {' '}
              · {recipe?.slots.find((slot) => slot.key === key)?.label ?? key}: {value}
            </span>
          ))}
        </p>
      )}
      {action.type === 'finish' && (
        <p className="lt-lab-brief-prompt">
          {action.upscale ? 'Upscale the clip' : `Re-run at ${action.tier ?? 'the final tier'}`} with the same prompt and seed.
        </p>
      )}
      {models.length > 0 && <p className="lt-lab-brief-models lt-faint">{models.map(modelName).join(', ')}</p>}
      {card.error && (
        <p className="lt-lab-runbar-error" role="alert">
          {card.error}
        </p>
      )}
      {!dismissed && (
        <div className="lt-lab-brief-actions">
          <button type="button" className="lt-btn lt-btn-sm" onClick={onRun} disabled={status === 'running'}>
            {status === 'running' ? 'Starting…' : status === 'ran' ? 'Run again' : 'Run'}
          </button>
          {action.type !== 'finish' && (
            <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm" onClick={() => onEdit(action)}>
              Edit
            </button>
          )}
          <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm" onClick={onDismiss}>
            Dismiss
          </button>
          {status === 'ran' && <span className="lt-faint lt-label">Started. It is in Compare.</span>}
        </div>
      )}
      {dismissed && <p className="lt-faint lt-label">Dismissed.</p>}
    </li>
  );
}
