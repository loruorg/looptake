/** The video prompt builder: a subject and the picked camera and look, as one prompt any video model reads. */

export interface PromptOption {
  readonly id: string;
  readonly name: string;
  /** What this choice writes into the prompt. */
  readonly text: string;
}

export interface PromptControl {
  readonly key: string;
  readonly label: string;
  /** `camera` text goes on the Camera line, `look` text on the Look line. */
  readonly part: 'camera' | 'look';
  readonly options: readonly PromptOption[];
}

export type PromptPicks = Readonly<Record<string, string>>;

const sentence = (text: string): string => {
  const trimmed = text.trim().replace(/\s+/g, ' ');
  if (trimmed === '') return '';
  const capital = trimmed.charAt(0).toUpperCase() + trimmed.slice(1);
  return /[.!?…]$/.test(capital) ? capital : `${capital}.`;
};

/** The prompt: the subject, then a Camera and a Look line for what was picked. Unknown ids add nothing. */
export function videoPrompt(subject: string, controls: readonly PromptControl[], picks: PromptPicks): string {
  const line = (part: PromptControl['part']) =>
    controls
      .filter((control) => control.part === part)
      .map((control) => sentence(control.options.find((option) => option.id === picks[control.key])?.text ?? ''))
      .filter(Boolean)
      .join(' ');
  const camera = line('camera');
  const look = line('look');
  return [sentence(subject), camera && `Camera: ${camera}`, look && `Look: ${look}`].filter(Boolean).join('\n\n');
}

/** A random pick for the first control and for `extra` of the others. `random` returns 0 to 1. */
export function surprise(controls: readonly PromptControl[], extra: number, random: () => number = Math.random): PromptPicks {
  const [first, ...rest] = controls;
  if (!first) return {};
  const others = [...rest];
  const chosen = [first];
  while (chosen.length <= extra && others.length) chosen.push(...others.splice(Math.floor(random() * others.length), 1));
  return Object.fromEntries(chosen.map(({ key, options }) => [key, options[Math.floor(random() * options.length)].id]));
}
