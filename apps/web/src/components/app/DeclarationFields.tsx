/**
 * The declarations control, shared by the composer and the automation planner (rules in
 * `src/lib/declarations.ts`).
 *
 * The audience question is radios with nothing preselected, so the form never answers for the
 * customer. TikTok's brand toggles have a third "not stated" option (key left off the wire). The
 * synthetic-media questions are required and have no default. ViceVox passes each answer to the
 * networks that take it.
 */
import type { DeclarationState, Stated } from '../../lib/declarations';
import {
  aiLabelNetworks,
  audienceAnswerDemanded,
  syntheticMediaQuestionApplies,
  tiktokDisclosuresApply,
} from '../../lib/declarations';
import { PLATFORM_INFO } from '../../data/platforms';
import type { NetworkId } from '../../data/platforms';

export interface DeclarationFieldsProps {
  readonly state: DeclarationState;
  readonly setState: (next: DeclarationState) => void;
  /** The networks the selection actually names. Nothing here is drawn for a network absent. */
  readonly chosen: readonly NetworkId[];
  /** Unique per form, so two of these on one page do not share a radio group. */
  readonly idPrefix: string;
  readonly disabled?: boolean;
  /** The refusal to show against the audience question, from `declarationProblems`. */
  readonly problem?: string | null;
  /** The refusal against the AI question, from `declarationProblems`. */
  readonly aiProblem?: string | null;
  /** The refusal against YouTube's synthetic-media question, from `declarationProblems`. */
  readonly syntheticProblem?: string | null;
}

/** One three-state answer, drawn as a row of radios. */
function Answer({
  name,
  value,
  onPick,
  disabled,
  labelledBy,
  describedBy,
  withUnstated,
}: {
  readonly name: string;
  readonly value: Stated;
  readonly onPick: (next: Stated) => void;
  readonly disabled: boolean;
  readonly labelledBy: string;
  readonly describedBy?: string;
  /** Whether "not stated" is an option a person may choose, or only a state they start in. */
  readonly withUnstated: boolean;
}) {
  const options: readonly { readonly key: string; readonly label: string; readonly answer: Stated }[] =
    withUnstated
      ? [
          { key: 'unstated', label: 'Not stated', answer: null },
          { key: 'yes', label: 'Yes', answer: true },
          { key: 'no', label: 'No', answer: false },
        ]
      : [
          { key: 'yes', label: 'Yes', answer: true },
          { key: 'no', label: 'No', answer: false },
        ];
  return (
    <div className="lt-radio-row" role="radiogroup" aria-labelledby={labelledBy} aria-describedby={describedBy}>
      {options.map((option) => (
        <label className="lt-check" key={option.key}>
          <input
            type="radio"
            name={name}
            checked={value === option.answer}
            disabled={disabled}
            onChange={() => onPick(option.answer)}
          />
          <span>{option.label}</span>
        </label>
      ))}
    </div>
  );
}

export default function DeclarationFields({
  state,
  setState,
  chosen,
  idPrefix,
  disabled = false,
  problem = null,
  aiProblem = null,
  syntheticProblem = null,
}: DeclarationFieldsProps) {
  const audience = audienceAnswerDemanded(chosen);
  const tiktok = tiktokDisclosuresApply(chosen);
  const aiLabel = aiLabelNetworks(chosen);
  const aiNames = PLATFORM_INFO.filter((info) => aiLabel.includes(info.id)).map((info) => info.short);
  const synthetic = syntheticMediaQuestionApplies(chosen);

  if (!audience && !tiktok && aiLabel.length === 0 && !synthetic) {
    return (
      <p className="lt-field-hint lt-faint">
        The accounts you picked ask for no declaration. TikTok, Instagram and YouTube accounts do.
      </p>
    );
  }

  return (
    <div className="lt-stack">
      {audience && (
        <div className="lt-field">
          <span className="lt-plan-label" id={`${idPrefix}-kids`}>
            Is this made for kids?
          </span>
          <Answer
            name={`${idPrefix}-kids-answer`}
            value={state.madeForKids}
            onPick={(next) => setState({ ...state, madeForKids: next })}
            disabled={disabled}
            labelledBy={`${idPrefix}-kids`}
            describedBy={`${idPrefix}-kids-hint${problem ? ` ${idPrefix}-kids-msg` : ''}`}
            withUnstated={false}
          />
          <p className="lt-field-hint lt-faint" id={`${idPrefix}-kids-hint`}>
            YouTube asks this of the person whose channel publishes, on
            every upload, and the answer is a statement about your own content rather than a
            setting. Looptake starts with it blank on purpose: an unticked box would be us answering
            it as no, for you, on a question your platform holds you to.
          </p>
          {problem && (
            <p className="lt-field-msg" id={`${idPrefix}-kids-msg`}>
              {problem}
            </p>
          )}
        </div>
      )}

      {synthetic && (
        <div className="lt-field">
          <span className="lt-plan-label" id={`${idPrefix}-synthetic`}>
            Does this video contain synthetic or altered media?
          </span>
          <Answer
            name={`${idPrefix}-synthetic-answer`}
            value={state.containsSyntheticMedia}
            onPick={(next) => setState({ ...state, containsSyntheticMedia: next })}
            disabled={disabled}
            labelledBy={`${idPrefix}-synthetic`}
            describedBy={`${idPrefix}-synthetic-hint${syntheticProblem ? ` ${idPrefix}-synthetic-msg` : ''}`}
            withUnstated={false}
          />
          <p className="lt-field-hint lt-faint" id={`${idPrefix}-synthetic-hint`}>
            YouTube&rsquo;s altered or synthetic content label, sent through ViceVox with the
            upload. Answer yes for anything a machine generated or altered: a described presenter,
            a generated room, a swapped voice. YouTube does not refuse an upload that says nothing,
            so this is Looptake asking rather than YouTube: almost everything published from here is
            generated, and we would rather you say so than have us say it for you.
          </p>
          {syntheticProblem && (
            <p className="lt-field-msg" id={`${idPrefix}-synthetic-msg`}>
              {syntheticProblem}
            </p>
          )}
        </div>
      )}

      {aiLabel.length > 0 && (
        <div className="lt-field">
          <span className="lt-plan-label" id={`${idPrefix}-aigc`}>
            Is this video AI-generated?
          </span>
          <Answer
            name={`${idPrefix}-aigc-answer`}
            value={state.aiGenerated}
            onPick={(next) => setState({ ...state, aiGenerated: next })}
            disabled={disabled}
            labelledBy={`${idPrefix}-aigc`}
            describedBy={`${idPrefix}-aigc-hint${aiProblem ? ` ${idPrefix}-aigc-msg` : ''}`}
            withUnstated={false}
          />
          <p className="lt-field-hint lt-faint" id={`${idPrefix}-aigc-hint`}>
            The AI-generated label on {aiNames.join(' and ')}, sent through ViceVox. It is a
            separate question from YouTube&rsquo;s, so one answer is never sent as the
            other. Optional for the network, and not optional here.
          </p>
          {aiProblem && (
            <p className="lt-field-msg" id={`${idPrefix}-aigc-msg`}>
              {aiProblem}
            </p>
          )}
        </div>
      )}

      {tiktok && (
        <>
          <div className="lt-field">
            <span className="lt-plan-label" id={`${idPrefix}-branded`}>
              Does this promote a third party in a paid partnership?
            </span>
            <Answer
              name={`${idPrefix}-branded-answer`}
              value={state.brandedContent}
              onPick={(next) => setState({ ...state, brandedContent: next })}
              disabled={disabled}
              labelledBy={`${idPrefix}-branded`}
              describedBy={`${idPrefix}-branded-hint`}
              withUnstated
            />
            <p className="lt-field-hint lt-faint" id={`${idPrefix}-branded-hint`}>
              TikTok&rsquo;s paid partnership disclosure, and optional. Left unstated, Looptake sends
              nothing and TikTok treats the post the way its own composer does when the toggle has
              not been touched.
            </p>
          </div>

          <div className="lt-field">
            <span className="lt-plan-label" id={`${idPrefix}-organic`}>
              Does this promote your own business?
            </span>
            <Answer
              name={`${idPrefix}-organic-answer`}
              value={state.brandOrganic}
              onPick={(next) => setState({ ...state, brandOrganic: next })}
              disabled={disabled}
              labelledBy={`${idPrefix}-organic`}
              describedBy={`${idPrefix}-organic-hint`}
              withUnstated
            />
            <p className="lt-field-hint lt-faint" id={`${idPrefix}-organic-hint`}>
              TikTok&rsquo;s self-promotion disclosure. Optional in the same way, and unstated
              sends nothing.
            </p>
          </div>
        </>
      )}
    </div>
  );
}
