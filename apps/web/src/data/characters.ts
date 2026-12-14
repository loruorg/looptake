/** UGC presenter presets. Each maps to the gender, age and appearance fields of the talking-head request. */
export interface UgcCharacter {
  readonly id: string;
  readonly name: string;
  readonly blurb: string;
  readonly gender: 'female' | 'male';
  readonly age: number;
  readonly appearance: string;
  /** Which palette token tints the preset's tile. Four presets, four marks. */
  readonly tint: 'accent' | 'signal' | 'mark' | 'accent-text';
}

export const UGC_CHARACTERS: readonly UgcCharacter[] = [
  {
    id: 'kitchen',
    name: 'Kitchen counter',
    blurb: 'Daylight, hand-held, product on the counter. Good for anything you can hold.',
    gender: 'female',
    age: 28,
    appearance: 'Casual knitwear, natural daylight, home kitchen behind, phone held at arm length',
    tint: 'accent',
  },
  {
    id: 'desk',
    name: 'Desk and monitor',
    blurb: 'Seated, screen glow, talking to the webcam. Reads as a real user.',
    gender: 'male',
    age: 34,
    appearance: 'Plain shirt, home office, monitor light on the face, webcam framing',
    tint: 'signal',
  },
  {
    id: 'street',
    name: 'Walk and talk',
    blurb: 'Outdoors and moving. Motion in frame holds attention.',
    gender: 'female',
    age: 24,
    appearance: 'Jacket, city street, walking while filming, overcast daylight',
    tint: 'accent-text',
  },
  {
    id: 'studio',
    name: 'Clean studio',
    blurb: 'Even light, plain wall, no distraction. For a claim that must be believed.',
    gender: 'male',
    age: 41,
    appearance: 'Neutral wall, soft key light, seated to camera, no props',
    tint: 'mark',
  },
];

/** Preset count. Derived; never type the number. */
export const UGC_PRESET_COUNT = UGC_CHARACTERS.length;

