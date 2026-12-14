/**
 * Effects: VFX and viral looks as one-step presets. A photo (or a clip, a character or a product)
 * goes in and one clip or picture comes out. The Lab's Effects picker loads one into Create; the
 * Apps screen runs one in one click, as a one-step app (`POST /apps/{id}/runs`).
 *
 * `step.settings.prompt` is the template: `{key}` slots name the inputs. It is written for the
 * first model in `step.models`, in plain physical words: what the camera sees, second by second.
 */
import type { Effect } from './presets';

/** The steps of an effect's page: open it, add the input, run. */
function howTo(name: string, add: string): readonly string[] {
  return [`Open Apps and pick ${name}, or pick it in the Effects of Create.`, add, 'Press Run and download the clip.'];
}

export const EFFECTS: readonly Effect[] = [
  {
    id: 'disintegrate',
    name: 'Disintegrate',
    summary: 'The subject breaks into dust and blows away',
    category: 'vfx',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'One clear subject in the middle of the frame.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'The camera holds still on {subject}. At 1 s the edges of {subject} start to crack into fine grey ash. From 2 s the ash lifts away in the wind, piece by piece, from the shoulders down, until nothing is left at 4 s. The background stays sharp and still. Soft wind sound, dry crackle.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    trending: true,
    tags: ['dust', 'snap', 'fade away', 'vfx'],
    slug: 'disintegrate',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-disintegrate-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-disintegrate.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-disintegrate.mp4',
      model: 'bytedance/seedance-2.0-mini',
    },
    seo: {
      title: 'Disintegration Effect: Turn a Photo to Dust with AI',
      description:
        'Upload one photo and watch the subject crack into ash and blow away. A 5-second disintegration effect clip for Reels, TikTok and Shorts.',
      steps: howTo('Disintegrate', 'Add a photo with one subject in the middle.'),
      faq: [
        {
          q: 'Can I use any photo?',
          a: 'Yes. One clear subject in the middle of the frame works best. Busy group photos break up less cleanly.',
        },
        {
          q: 'How long is the clip?',
          a: 'Five seconds, vertical 9:16. Change the length and frame in Create if you need more.',
        },
      ],
    },
  },
  {
    id: 'melt',
    name: 'Melt',
    summary: 'The subject melts into a glossy puddle',
    category: 'vfx',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'One clear subject in the middle of the frame.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'The camera holds still on {subject}. At 1 s {subject} starts to soften and sag like warm wax. From 2 s the shape slides down and pools on the floor in a thick glossy puddle that keeps the colours of {subject}. At 4.5 s only the puddle is left. Slow wet dripping sounds.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    trending: true,
    tags: ['melting', 'liquid', 'wax', 'vfx'],
    slug: 'melt',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-melt-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-melt.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-melt.mp4',
      model: 'bytedance/seedance-2.0-mini',
    },
    seo: {
      title: 'Melt Effect: Make Anything Melt in a Photo with AI',
      description:
        'Turn a photo into a clip where the subject softens like warm wax and slides into a glossy puddle. A 5-second melt effect for Reels, TikTok and Shorts.',
      steps: howTo('Melt', 'Add a photo of a person, a pet or an object.'),
      faq: [
        {
          q: 'Does the melt keep the colours?',
          a: 'Yes. The puddle keeps the colours of the subject, so the change reads at a glance.',
        },
        {
          q: 'Can I melt an object, not a person?',
          a: 'Yes. Ice cream, candles, cars and toys all work. Name the object in the subject field.',
        },
      ],
    },
  },
  {
    id: 'inflate',
    name: 'Inflate',
    summary: 'The subject puffs up like a balloon and floats',
    category: 'vfx',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'One clear subject in the middle of the frame.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'The camera holds on {subject}. At 1 s {subject} starts to puff up like a balloon, round and shiny, still the same colours. At 3 s the round shape lifts off the ground and floats up out of the top of the frame. Rubbery squeaks and a soft whoosh.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    trending: true,
    tags: ['balloon', 'puff', 'float', 'funny'],
    slug: 'inflate',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-inflate-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-inflate.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-inflate.mp4',
      model: 'bytedance/seedance-2.0-mini',
    },
    seo: {
      title: 'Inflate Effect: Blow Up Anything Like a Balloon',
      description:
        'Make the subject of a photo puff up like a shiny balloon and float away. A fun 5-second inflate effect clip from one photo, ready for social posts.',
      steps: howTo('Inflate', 'Add a photo with one subject in the middle.'),
      faq: [
        {
          q: 'Is the inflate effect free to try?',
          a: 'You can run it on a cheap model first, then run the take you like at a higher quality.',
        },
        {
          q: 'Does it work on pets?',
          a: 'Yes. Pets and toys look funny when they puff up. Keep the whole body in the frame.',
        },
      ],
    },
  },
  {
    id: 'levitate',
    name: 'Levitate',
    summary: 'The subject rises off the ground and floats',
    category: 'vfx',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'One clear subject in the middle of the frame.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'The camera holds still on {subject}. At 1 s {subject} slowly rises off the ground, feet and shadow separate, dust and small stones lift with them. At 3 s {subject} floats half a metre in the air, turning a little, calm. A low hum.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    trending: true,
    tags: ['float', 'magic', 'fly', 'anti gravity'],
    slug: 'levitate',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-levitate-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-levitate.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-levitate.mp4',
      model: 'bytedance/seedance-2.0-mini',
    },
    seo: {
      title: 'Levitation Effect: Make Someone Float with AI',
      description:
        'Make the person in your photo rise off the ground and float in the air, with dust and stones lifting around them. A 5-second levitation clip from one photo.',
      steps: howTo('Levitate', 'Add a full-body photo with the feet in the frame.'),
      faq: [
        {
          q: 'Do I need the feet in the photo?',
          a: 'It looks best when the feet and the ground are in the frame, so the lift is clear.',
        },
        {
          q: 'Can objects levitate too?',
          a: 'Yes. Cars, cups and chairs work. Write the object in the subject field.',
        },
      ],
    },
  },
  {
    id: 'explode',
    name: 'Explode',
    summary: 'The subject bursts into colourful pieces',
    category: 'vfx',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'One clear subject in the middle of the frame.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'The camera holds on {subject}. At 1 s cracks of bright light run across {subject}. At 1.5 s {subject} bursts into thousands of colourful pieces that fly toward the camera in slow motion, then drift and settle. The background stays the same. A deep boom, then soft tinkling.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    trending: true,
    tags: ['explosion', 'burst', 'boom', 'vfx'],
    slug: 'explode',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-explode-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-explode.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-explode.mp4',
      model: 'bytedance/seedance-2.0-mini',
    },
    seo: {
      title: 'Explode Effect: Burst a Photo into Pieces with AI',
      description:
        'Make the subject of a photo burst into thousands of colourful pieces that fly at the camera in slow motion. A 5-second explosion effect from one photo.',
      steps: howTo('Explode', 'Add a photo with one subject in the middle.'),
      faq: [
        {
          q: 'Is the explosion realistic?',
          a: 'It is a stylised burst of colourful pieces, not fire or smoke, so it is safe for most platforms.',
        },
        {
          q: 'Can I add sound?',
          a: 'Yes. The clip comes with a boom and the sound of pieces falling.',
        },
      ],
    },
  },
  {
    id: 'freeze',
    name: 'Freeze',
    summary: 'The subject freezes into ice',
    category: 'vfx',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'One clear subject in the middle of the frame.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'The camera holds on {subject}. At 1 s frost spreads over {subject} from the feet up, white crystals grow fast. At 3 s {subject} is a clear blue ice statue, cold mist rolls off it and small icicles hang down. Crackling ice sounds.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    trending: true,
    tags: ['ice', 'frozen', 'frost', 'winter'],
    slug: 'freeze',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-freeze-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-freeze.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-freeze.mp4',
      model: 'bytedance/seedance-2.0-mini',
    },
    seo: {
      title: 'Freeze Effect: Turn a Photo into Ice with AI',
      description:
        'Watch frost climb over the subject until it becomes a clear ice statue with cold mist rolling off. A 5-second freeze effect from one photo, with sound.',
      steps: howTo('Freeze', 'Add a photo with one subject in the middle.'),
      faq: [
        {
          q: 'Can I freeze a product?',
          a: 'Yes. Drinks and food look great frozen. Name the product in the subject field.',
        },
        {
          q: 'Is there sound?',
          a: 'Yes. The clip has the crackle of ice forming.',
        },
      ],
    },
  },
  {
    id: 'set-on-fire',
    name: 'Set on fire',
    summary: 'Flames rise around the subject',
    category: 'vfx',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'One clear subject in the middle of the frame.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'The camera holds on {subject}. At 1 s small orange flames appear around the edges of {subject} without harming them. From 2 s the flames grow into a bright ring of fire that lights the whole scene warm orange, sparks rise into the air. {subject} stays calm and unhurt. Roaring fire, crackle.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    trending: true,
    tags: ['fire', 'flames', 'on fire', 'hot'],
    slug: 'on-fire-effect',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-set-on-fire-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-set-on-fire.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-set-on-fire.mp4',
      model: 'bytedance/seedance-2.0-mini',
    },
    seo: {
      title: 'On Fire Effect: Add Flames to a Photo with AI',
      description:
        'Add a ring of bright flames around the subject of your photo, with sparks and warm orange light. A 5-second fire effect for edits, ads and memes.',
      steps: howTo('Set on fire', 'Add a photo with one subject in the middle.'),
      faq: [
        {
          q: 'Does the person get hurt in the clip?',
          a: 'No. The flames ring the subject and the prompt keeps them calm and unhurt.',
        },
        {
          q: 'Can I use it for a product ad?',
          a: 'Yes. Hot sauce, grills and sneakers look strong with flames. Name the product.',
        },
      ],
    },
  },
  {
    id: 'turn-to-gold',
    name: 'Turn to gold',
    summary: 'The subject turns into shining gold',
    category: 'vfx',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'One clear subject in the middle of the frame.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'The camera holds on {subject}. At 1 s a gold shine starts at the top of {subject} and flows down over the whole surface like liquid metal. At 3.5 s {subject} is a polished solid gold statue that reflects the room, a slow glint passes across it. A bright metallic chime.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    trending: true,
    tags: ['gold', 'golden', 'statue', 'midas'],
    slug: 'turn-to-gold',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-turn-to-gold-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-turn-to-gold.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-turn-to-gold.mp4',
      model: 'bytedance/seedance-2.0-mini',
    },
    seo: {
      title: 'Turn to Gold Effect: Make a Golden Statue with AI',
      description:
        'Turn the subject of your photo into a polished gold statue as liquid gold flows over it. A 5-second gold effect with a bright chime, from one photo.',
      steps: howTo('Turn to gold', 'Add a photo with one subject in the middle.'),
      faq: [
        {
          q: 'What subjects look best in gold?',
          a: 'People, pets and sneakers. A plain background makes the gold shine stand out.',
        },
        {
          q: 'Can I pick another metal?',
          a: 'Yes. Open it in Create and change gold to silver, bronze or chrome in the prompt.',
        },
      ],
    },
  },
  {
    id: 'shatter',
    name: 'Shatter',
    summary: 'The subject cracks and breaks like glass',
    category: 'vfx',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'One clear subject in the middle of the frame.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'The camera holds on {subject}. At 1 s a crack runs across {subject} like glass. At 2 s {subject} shatters into sharp glass shards that fly out in slow motion and catch the light, then fall to the floor. Loud glass break, tinkling shards.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    trending: true,
    tags: ['glass', 'break', 'crack', 'smash'],
    slug: 'shatter',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-shatter-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-shatter.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-shatter.mp4',
      model: 'bytedance/seedance-2.0-mini',
    },
    seo: {
      title: 'Shatter Effect: Break a Photo Like Glass with AI',
      description:
        'Make the subject of a photo crack and shatter like glass, with shards that fly in slow motion and catch the light. A 5-second shatter effect with sound.',
      steps: howTo('Shatter', 'Add a photo with one subject in the middle.'),
      faq: [
        {
          q: 'Is there sound?',
          a: 'Yes. A glass break and the tinkle of falling shards.',
        },
        {
          q: 'Can I shatter text or a logo?',
          a: 'Yes, if the logo is yours. Add it as the photo on a plain background.',
        },
      ],
    },
  },
  {
    id: 'burn-to-ash',
    name: 'Burn to ash',
    summary: 'The subject burns away like paper',
    category: 'vfx',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'One clear subject in the middle of the frame.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'The camera holds on {subject}. At 1 s a glowing orange edge appears at the bottom of {subject} like burning paper. The edge climbs up and leaves black curling ash that floats away. At 4 s nothing is left but drifting embers. Soft crackle.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    tags: ['burn', 'ash', 'paper', 'embers'],
    slug: 'burn-to-ash',
    seo: {
      title: 'Burn to Ash Effect: Burn a Photo Away with AI',
      description:
        'Make the subject of a photo burn away like paper, with a glowing edge, curling black ash and drifting embers. A 5-second burn effect from one photo.',
      steps: howTo('Burn to ash', 'Add a photo with one subject in the middle.'),
      faq: [
        {
          q: 'How is this different from Disintegrate?',
          a: 'Burn to ash has a glowing edge and embers like paper. Disintegrate turns to grey dust in the wind.',
        },
        {
          q: 'Does it work on old photos?',
          a: 'Yes. It is a strong ending for a memory or a breakup edit.',
        },
      ],
    },
  },
  {
    id: 'liquid-metal',
    name: 'Liquid metal',
    summary: 'The subject turns to flowing chrome',
    category: 'vfx',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'One clear subject in the middle of the frame.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'The camera holds on {subject}. At 1 s {subject} turns to mirror chrome from the centre out. At 2.5 s the chrome ripples like liquid, reflects the room and reforms into the same shape. Deep wobbling metallic sound.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    tags: ['chrome', 'mercury', 'metal', 'liquid'],
    slug: 'liquid-metal',
    seo: {
      title: 'Liquid Metal Effect: Turn a Photo to Chrome with AI',
      description:
        'Turn the subject of your photo into flowing mirror chrome that ripples like liquid and reforms. A 5-second liquid metal effect, made from one photo.',
      steps: howTo('Liquid metal', 'Add a photo with one subject in the middle.'),
      faq: [
        {
          q: 'What makes the chrome look real?',
          a: 'A photo with some light and colour around the subject, so the chrome has something to reflect.',
        },
        {
          q: 'Can I loop the clip?',
          a: 'Yes. The shape reforms at the end, so it loops well.',
        },
      ],
    },
  },
  {
    id: 'crystal',
    name: 'Crystal',
    summary: 'The subject turns into clear crystal',
    category: 'vfx',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'One clear subject in the middle of the frame.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'The camera holds on {subject}. At 1 s clear crystal facets grow over {subject}. At 3 s {subject} is a cut crystal statue, light splits into small rainbows that dance on the walls. Soft glassy chimes.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    tags: ['diamond', 'glass', 'crystal', 'rainbow'],
    slug: 'crystal',
    seo: {
      title: 'Crystal Effect: Turn a Photo into Crystal with AI',
      description:
        'Turn the subject of your photo into a cut crystal statue that splits the light into small rainbows. A 5-second crystal effect with soft chimes.',
      steps: howTo('Crystal', 'Add a photo with one subject in the middle.'),
      faq: [
        {
          q: 'Where does this effect work best?',
          a: 'Jewellery, perfume and beauty edits. A dark background makes the rainbows show.',
        },
        {
          q: 'Can I change the colour of the crystal?',
          a: 'Yes. Open it in Create and write a colour, such as pink or blue crystal.',
        },
      ],
    },
  },
  {
    id: 'hologram',
    name: 'Hologram',
    summary: 'The subject becomes a blue hologram',
    category: 'vfx',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'One clear subject in the middle of the frame.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'The camera holds on {subject}. At 1 s scan lines sweep over {subject} and the colour drains to glowing cyan. At 2 s {subject} is a flickering blue hologram, see-through, with thin lines and small glitches. A soft electric hum.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    tags: ['sci-fi', 'projection', 'futuristic', 'glitch'],
    slug: 'hologram',
    seo: {
      title: 'Hologram Effect: Turn a Photo into a Hologram',
      description:
        'Turn the subject of your photo into a flickering blue hologram with scan lines and small glitches. A 5-second sci-fi effect, made from one photo.',
      steps: howTo('Hologram', 'Add a photo with one subject in the middle.'),
      faq: [
        {
          q: 'Is it good for tech ads?',
          a: 'Yes. It suits product launches, games and sci-fi edits.',
        },
        {
          q: 'Can the hologram talk?',
          a: 'Open it in Create, add a spoken line in quotes and run it on a video model with dialogue.',
        },
      ],
    },
  },
  {
    id: 'x-ray',
    name: 'X-ray',
    summary: 'An x-ray scan passes over the subject',
    category: 'vfx',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'One clear subject in the middle of the frame.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'The camera holds on {subject}. At 1 s a bright scanner bar moves slowly down over {subject}. Where it passes, {subject} shows as a blue-white x-ray image with a cartoon skeleton inside. At 4 s the bar leaves and the normal image comes back. Beeping scanner sound.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    tags: ['skeleton', 'scan', 'funny', 'airport'],
    slug: 'x-ray',
    seo: {
      title: 'X-Ray Effect: Scan a Photo with a Funny X-Ray',
      description:
        'Pass a scanner bar over your photo and show a cartoon x-ray of the subject, skeleton and all. A funny 5-second x-ray effect with a beeping scan sound.',
      steps: howTo('X-ray', 'Add a photo of a person, a pet or a bag.'),
      faq: [
        {
          q: 'Is the skeleton real?',
          a: 'No. It is a cartoon x-ray for fun, not a medical image.',
        },
        {
          q: 'Can I hide a joke in the scan?',
          a: 'Yes. Open it in Create and write what the scan shows, such as a pizza in a cat.',
        },
      ],
    },
  },
  {
    id: 'glitch',
    name: 'Glitch',
    summary: 'Digital glitches tear the image apart',
    category: 'vfx',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'One clear subject in the middle of the frame.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'The camera holds on {subject}. At 1 s the image starts to glitch: colour channels split, blocks tear sideways and lines of noise roll through. At 3 s the glitch peaks, then snaps back to the clean image at 4.5 s. Digital crackle and buzz.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    tags: ['datamosh', 'digital', 'error', 'vhs'],
    slug: 'glitch',
    seo: {
      title: 'Glitch Effect: Add Digital Glitches to a Photo',
      description:
        'Make your photo glitch: colour channels split, blocks tear and noise rolls through before it snaps back. A 5-second digital glitch effect from one photo.',
      steps: howTo('Glitch', 'Add any photo.'),
      faq: [
        {
          q: 'Does it work for a transition?',
          a: 'Yes. The clean image comes back at the end, so it cuts well to the next shot.',
        },
        {
          q: 'Can I glitch a video?',
          a: 'Add a frame of your video as the photo, or use Create with your clip.',
        },
      ],
    },
  },
  {
    id: 'balloon-float',
    name: 'Balloon float',
    summary: 'Balloons lift the subject into the sky',
    category: 'vfx',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'One clear subject in the middle of the frame.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'The camera holds on {subject}. At 1 s a bunch of colourful balloons appears tied to {subject}. At 2 s the balloons lift {subject} gently off the ground and carry them up into a blue sky, swaying a little. Light cheerful whoosh.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    tags: ['balloons', 'fly', 'up', 'cute'],
    slug: 'balloon-float',
    seo: {
      title: 'Balloon Float Effect: Fly Away on Balloons with AI',
      description:
        'Tie a bunch of colourful balloons to the subject of your photo and watch them float up into the sky. A cute 5-second balloon effect for birthdays and posts.',
      steps: howTo('Balloon float', 'Add a photo with one subject in the middle.'),
      faq: [
        {
          q: 'Is it good for a birthday post?',
          a: 'Yes. Pick a photo of the birthday person or a pet.',
        },
        {
          q: 'Can I change the balloon colours?',
          a: 'Yes. Open it in Create and write the colours in the prompt.',
        },
      ],
    },
  },
  {
    id: 'transformation',
    name: 'Transformation',
    summary: 'A quick spin into a new outfit and power',
    category: 'transform',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'One clear subject in the middle of the frame.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
      {
        key: 'into',
        kind: 'text',
        label: 'What they turn into',
        optional: true,
        placeholder: 'a hero in shining silver armour',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'The camera holds on {subject}. At 1 s {subject} spins once on the spot and a swirl of light wraps around them. At 2.5 s the light bursts away and {subject} is now {into}, same face, a proud pose. Whoosh, then a deep impact hit.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    trending: true,
    tags: ['glow up', 'outfit change', 'superhero', 'spin'],
    slug: 'ai-transformation-effect',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-transformation-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-transformation.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-transformation.mp4',
      model: 'bytedance/seedance-2.0-mini',
    },
    seo: {
      title: 'AI Transformation Effect: Spin into a New Look',
      description:
        'One spin and a swirl of light, and the person in your photo becomes a hero, a knight or anything you write. A 5-second transformation clip from one photo.',
      steps: howTo('Transformation', 'Add a photo of a person and write what they turn into.'),
      faq: [
        {
          q: 'Does the face stay the same?',
          a: 'Yes. The prompt keeps the same face. A clear front-on photo works best.',
        },
        {
          q: 'What can I turn into?',
          a: 'Anything you can describe: a knight, an astronaut, a pop star, a wizard.',
        },
      ],
    },
  },
  {
    id: 'toy-to-real',
    name: 'Toy to real',
    summary: 'A toy grows into the real thing',
    category: 'transform',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'A photo of a toy on a table.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the toy car',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'The camera holds on {subject} on a table. At 1 s {subject} starts to grow and its plastic turns into real materials: metal, glass, rubber. At 3.5 s it is the full-size real thing, the table is gone and it stands in a real street. Rising whoosh, a real engine or sound at the end.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    tags: ['toy', 'grow', 'real life', 'reveal'],
    slug: 'toy-to-real',
    seo: {
      title: 'Toy to Real Effect: Turn a Toy into the Real Thing',
      description:
        'Make a toy in your photo grow into the full-size real thing, plastic turning to metal and glass. A 5-second toy to real reveal for posts and ads.',
      steps: howTo('Toy to real', 'Add a photo of a toy on a table.'),
      faq: [
        {
          q: 'What toys work best?',
          a: 'Cars, planes, robots and dolls with a clear shape.',
        },
        {
          q: 'Is this good for a gift reveal?',
          a: 'Yes. It works well for December and birthday posts.',
        },
      ],
    },
  },
  {
    id: 'time-ageing',
    name: 'Time ageing',
    summary: 'The subject ages through the years',
    category: 'transform',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'A clear face, front on.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'The camera holds on the face of {subject}. Over 5 seconds {subject} ages smoothly from young to old: the hair greys, lines appear around the eyes, the skin softens. Same person, same pose, same light. A soft ticking clock.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    tags: ['aging', 'old', 'time', 'face'],
    slug: 'time-ageing',
    seo: {
      title: 'Ageing Effect: See Yourself Grow Old with AI',
      description:
        'Watch the face in your photo age smoothly from young to old in five seconds, the same person, pose and light. A time ageing effect from one photo.',
      steps: howTo('Time ageing', 'Add a clear photo of a face, front on.'),
      faq: [
        {
          q: 'Can I go the other way, old to young?',
          a: 'Yes. Open it in Create and swap the words young and old.',
        },
        {
          q: 'Does it keep the face?',
          a: 'Yes. A clear front-on photo in even light keeps the person easy to know.',
        },
      ],
    },
  },
  {
    id: 'plushie',
    name: 'Plushie',
    summary: 'The subject turns into a soft plush toy',
    category: 'style',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'One clear subject in the middle of the frame.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'The camera holds on {subject}. At 1 s soft fabric spreads over {subject}, with stitched seams and button eyes. At 3 s {subject} is a cute plush toy on the same spot, it gives a small squishy bounce. Soft squeak.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    trending: true,
    tags: ['plush', 'toy', 'cute', 'kawaii'],
    slug: 'plushie-effect',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-plushie-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-plushie.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-plushie.mp4',
      model: 'bytedance/seedance-2.0-mini',
    },
    seo: {
      title: 'Plushie Effect: Turn Yourself into a Plush Toy',
      description:
        'Turn the person or pet in your photo into a cute plush toy with stitched seams and button eyes. A soft 5-second plushie effect made from one photo.',
      steps: howTo('Plushie', 'Add a photo with one subject in the middle.'),
      faq: [
        {
          q: 'Can I get a still plushie picture?',
          a: 'Yes. Use the Plushie app for a still photo of the plush toy.',
        },
        {
          q: 'Do pets work?',
          a: 'Yes. Pets make some of the cutest plushies.',
        },
      ],
    },
  },
  {
    id: 'claymation',
    name: 'Claymation',
    summary: 'The scene turns into stop-motion clay',
    category: 'style',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'Any photo.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'At 0 s the photo turns into stop-motion claymation: {subject} and everything around them become plasticine with visible thumbprints. {subject} waves and smiles with slightly jerky frame-by-frame motion on a tiny handmade set. Soft tabletop light.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    trending: true,
    tags: ['clay', 'stop motion', 'plasticine', 'handmade'],
    slug: 'claymation-effect',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-claymation-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-claymation.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-claymation.mp4',
      model: 'bytedance/seedance-2.0-mini',
    },
    seo: {
      title: 'Claymation Effect: Turn a Photo into Clay Animation',
      description:
        'Turn any photo into stop-motion claymation, with plasticine thumbprints and frame-by-frame motion on a tiny handmade set. A 5-second clay effect.',
      steps: howTo('Claymation', 'Add any photo.'),
      faq: [
        {
          q: 'Does it look like real stop motion?',
          a: 'Yes. The motion is a little jerky and the clay shows thumbprints, as in handmade work.',
        },
        {
          q: 'Can I make a longer claymation story?',
          a: 'Yes. Start a production and pick the Claymation look for every shot.',
        },
      ],
    },
  },
  {
    id: '3d-figure',
    name: '3D figure',
    summary: 'The subject becomes a collectible figure',
    category: 'style',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'One clear subject in the middle of the frame.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'The camera starts on {subject}. At 1 s {subject} shrinks and turns into a glossy collectible figure, about 20 cm tall, on a round clear base on a desk. The camera slowly pushes in, a box with the same figure stands behind it. Soft desk lamp light.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    trending: true,
    tags: ['figurine', 'collectible', 'toy', 'action figure'],
    slug: '3d-figure-effect',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-3d-figure-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-3d-figure.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-3d-figure.mp4',
      model: 'bytedance/seedance-2.0-mini',
    },
    seo: {
      title: '3D Figure Effect: Become a Collectible Figure',
      description:
        'Turn the person in your photo into a glossy collectible figure on a desk, with its box behind it. A 5-second 3D figure effect made from one photo.',
      steps: howTo('3D figure', 'Add a photo with one subject in the middle.'),
      faq: [
        {
          q: 'Can I get a still image of the figure?',
          a: 'Yes. Use the 3D figure app for a still product shot of the figure.',
        },
        {
          q: 'Can I add a name on the box?',
          a: 'Open it in Create and write the name on the box in the prompt.',
        },
      ],
    },
  },
  {
    id: 'hand-drawn-anime',
    name: 'Hand-drawn anime',
    summary: 'The photo turns into a hand-painted anime scene',
    category: 'style',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'Any photo.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'At 0 s the photo turns into a hand-painted 2D anime scene: soft watercolour backgrounds, clean ink lines, warm light. {subject} looks around and smiles, hair moving in a gentle breeze, clouds drift slowly in a bright sky. Soft wind and birds.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    trending: true,
    tags: ['anime', 'hand drawn', 'watercolour', 'cartoon'],
    slug: 'hand-drawn-anime-effect',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-hand-drawn-anime-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-hand-drawn-anime.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-hand-drawn-anime.mp4',
      model: 'bytedance/seedance-2.0-mini',
    },
    seo: {
      title: 'Hand-Drawn Anime Effect: Photo to Anime Video',
      description:
        'Turn any photo into a hand-painted anime scene with soft watercolour skies, clean ink lines and gentle motion. A 5-second anime effect from one photo.',
      steps: howTo('Hand-drawn anime', 'Add any photo of a person or a place.'),
      faq: [
        {
          q: 'Is this a copy of a famous studio?',
          a: 'No. It is a general hand-painted anime look, not any studio’s art.',
        },
        {
          q: 'Can I make a whole anime short?',
          a: 'Yes. Start a production and pick the Anime genre for every shot.',
        },
      ],
    },
  },
  {
    id: 'paper-cutout',
    name: 'Paper cutout',
    summary: 'The scene turns into layered paper',
    category: 'style',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'Any photo.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'At 0 s the photo turns into a layered paper cutout scene: flat coloured paper shapes with soft shadows between the layers. {subject} moves like a paper puppet, the layers shift with gentle parallax. Rustling paper sounds.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    tags: ['paper', 'craft', 'cutout', 'papercraft'],
    slug: 'paper-cutout',
    seo: {
      title: 'Paper Cutout Effect: Turn a Photo into Paper Art',
      description:
        'Turn any photo into a layered paper cutout scene where the subject moves like a paper puppet and the layers shift with depth. A 5-second paper effect.',
      steps: howTo('Paper cutout', 'Add any photo.'),
      faq: [
        {
          q: 'Is it good for kids content?',
          a: 'Yes. The soft paper look suits stories and explainers.',
        },
        {
          q: 'Can I pick the paper colours?',
          a: 'Open it in Create and write the colours you want.',
        },
      ],
    },
  },
  {
    id: 'comic-book',
    name: 'Comic book',
    summary: 'The photo becomes a living comic page',
    category: 'style',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'Any photo.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'At 0 s the photo turns into a bold comic book panel: thick ink lines, halftone dots, flat bright colours. {subject} strikes an action pose, speed lines burst behind them and a blank speech bubble pops in. Punchy whoosh.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    trending: true,
    tags: ['comic', 'halftone', 'pop art', 'superhero'],
    slug: 'comic-book-effect',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-comic-book-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-comic-book.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-comic-book.mp4',
      model: 'bytedance/seedance-2.0-mini',
    },
    seo: {
      title: 'Comic Book Effect: Turn a Photo into a Comic',
      description:
        'Turn your photo into a bold comic book panel with ink lines, halftone dots and speed lines as the subject strikes an action pose. A 5-second comic effect.',
      steps: howTo('Comic book', 'Add any photo.'),
      faq: [
        {
          q: 'Can I put words in the speech bubble?',
          a: 'Open it in Create and write the words in quotes. Short words work best.',
        },
        {
          q: 'Does it work for group photos?',
          a: 'Yes, with up to three people.',
        },
      ],
    },
  },
  {
    id: 'pixel-game',
    name: 'Pixel game',
    summary: 'The subject becomes a retro game character',
    category: 'style',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'Any photo.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'At 0 s the photo turns into a 16-bit pixel art video game level. {subject} is a pixel character who runs and jumps across platforms and grabs a shining coin, a score counter ticks up in the corner. Chiptune jump and coin sounds.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    tags: ['8-bit', '16-bit', 'retro game', 'pixel art'],
    slug: 'pixel-game',
    seo: {
      title: 'Pixel Game Effect: Become a Retro Game Character',
      description:
        'Turn the person in your photo into a 16-bit pixel art game character who runs, jumps and grabs a coin. A 5-second retro game effect with chiptune sounds.',
      steps: howTo('Pixel game', 'Add any photo.'),
      faq: [
        {
          q: 'Is the game real?',
          a: 'No. It is a short clip in a pixel art style, not a playable game.',
        },
        {
          q: 'Can I choose the game style?',
          a: 'Open it in Create and write 8-bit, 16-bit or a platform you like.',
        },
      ],
    },
  },
  {
    id: 'renaissance',
    name: 'Renaissance',
    summary: 'The photo becomes a living oil painting',
    category: 'style',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'A portrait.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'At 0 s the photo turns into a classical oil painting with visible brush strokes, warm varnish and dark background. {subject} blinks, turns slightly toward the viewer and a faint smile appears. Gentle candle flicker on the canvas. Quiet room tone.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    tags: ['oil painting', 'classic art', 'portrait', 'museum'],
    slug: 'renaissance-painting-effect',
    seo: {
      title: 'Renaissance Painting Effect: A Living Oil Portrait',
      description:
        'Turn a portrait into a classical oil painting that comes to life: brush strokes, warm varnish and a subject who blinks and smiles. A 5-second art effect.',
      steps: howTo('Renaissance', 'Add a portrait, front on.'),
      faq: [
        {
          q: 'Does it look like a real painting?',
          a: 'Yes. The brush strokes and varnish show, and the subject moves only a little.',
        },
        {
          q: 'Can I use a pet?',
          a: 'Yes. Pets in oil portraits are a favourite.',
        },
      ],
    },
  },
  {
    id: 'lo-fi-loop',
    name: 'Lo-fi loop',
    summary: 'A calm looping scene with soft motion',
    category: 'style',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'A calm scene: a room, a window, a street.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'a quiet room by a rainy window',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'A calm lo-fi loop of {subject}: rain runs down the window, a desk lamp glows, steam rises from a cup, a cat breathes slowly. Nothing else moves. The last frame matches the first so it loops. Soft rain and a slow lo-fi beat.',
        firstFrame: '{photo}',
        seconds: 8,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    tags: ['lofi', 'loop', 'cozy', 'study'],
    slug: 'lofi-loop-video',
    seo: {
      title: 'Lo-Fi Loop Video: Turn a Photo into a Cozy Loop',
      description:
        'Turn a calm photo into a cozy lo-fi loop with rain on the window, a glowing lamp and steam from a cup. An 8-second loop for streams and study videos.',
      steps: howTo('Lo-fi loop', 'Add a calm photo of a room or a window.'),
      faq: [
        {
          q: 'Does it loop smoothly?',
          a: 'The prompt asks for a last frame that matches the first. Pick the take that loops best.',
        },
        {
          q: 'Can I make it longer?',
          a: 'Yes. Join several takes in Create with Join clips.',
        },
      ],
    },
  },
  {
    id: 'tiny-me',
    name: 'Tiny me',
    summary: 'A tiny version of you on a desk',
    category: 'scale',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo of you',
        hint: 'Your full body, front on.',
      },
      {
        key: 'place',
        kind: 'text',
        label: 'Where tiny you is',
        optional: true,
        placeholder: 'on a coffee cup on a café table',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.5', 'bytedance/seedance-2.0-mini', 'kwaivgi/kling-v3.0-pro'],
      needs: ['reference'],
      settings: {
        prompt:
          'A real phone video of a tiny version of the person in the reference picture, 5 cm tall, standing {place}. Same face, hair and clothes. At 1 s they wave at the camera, at 3 s they sit down and swing their legs. Real light and shadows. Café sounds.',
        references: ['{photo}'],
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    trending: true,
    tags: ['mini me', 'tiny person', 'miniature', 'cute'],
    slug: 'tiny-me-effect',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-tiny-me-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-tiny-me.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-tiny-me.mp4',
      model: 'bytedance/seedance-2.0-mini',
    },
    seo: {
      title: 'Tiny Me Effect: Put a Mini You in Real Life with AI',
      description:
        'Make a 5 cm tall version of you that waves and sits on a coffee cup, a hand or a keyboard. A cute 5-second tiny me clip from one full-body photo.',
      steps: howTo('Tiny me', 'Add a full-body photo of yourself and say where tiny you is.'),
      faq: [
        {
          q: 'Does tiny me look like me?',
          a: 'Yes. A full-body front photo in good light gives the closest match.',
        },
        {
          q: 'Can I use my own video as the background?',
          a: 'Character in your footage puts a character into your own phone video.',
        },
      ],
    },
  },
  {
    id: 'giant-product',
    name: 'Giant product',
    summary: 'Your product towers over a city',
    category: 'scale',
    output: 'video',
    inputs: [
      {
        key: 'product',
        kind: 'product',
        label: 'Product',
        hint: 'A clear photo on a plain background.',
      },
      {
        key: 'productName',
        kind: 'text',
        label: 'Product name',
        optional: true,
        placeholder: 'the bottle',
      },
      {
        key: 'city',
        kind: 'text',
        label: 'Where',
        optional: true,
        placeholder: 'a busy city square at golden hour',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.5', 'bytedance/seedance-2.0-mini', 'kwaivgi/kling-v3.0-pro'],
      needs: ['reference'],
      settings: {
        prompt:
          'A wide cinematic shot of {productName} from the reference picture, giant, 50 metres tall, standing in {city}. Same shape, colours and label. People and cars look tiny around it. The camera cranes up slowly from street level to its top. Crowd sounds and a deep swell.',
        references: ['{product}'],
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    trending: true,
    tags: ['product ad', 'giant', 'billboard', 'cgi'],
    slug: 'giant-product-effect',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-giant-product-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-giant-product.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-giant-product.mp4',
      model: 'bytedance/seedance-2.0-mini',
    },
    seo: {
      title: 'Giant Product Effect: Put Your Product in a City',
      description:
        'Make your product stand 50 metres tall in a city square while people walk below and the camera cranes up. A 5-second giant product clip for ads.',
      steps: howTo('Giant product', 'Add a product photo on a plain background.'),
      faq: [
        {
          q: 'Does it keep my label?',
          a: 'It keeps the shape and colours. Small text on a label can change, so check the take.',
        },
        {
          q: 'Which places work?',
          a: 'City squares, beaches, deserts and train stations all read well.',
        },
      ],
    },
  },
  {
    id: 'snow-globe',
    name: 'Snow globe',
    summary: 'The subject inside a shaken snow globe',
    category: 'scale',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'One clear subject in the middle of the frame.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.5', 'bytedance/seedance-2.0-mini', 'kwaivgi/kling-v3.0-pro'],
      needs: ['reference'],
      settings: {
        prompt:
          'A close shot of a glass snow globe on a wooden table. Inside is a tiny {subject} from the reference picture, same face and clothes, on a snowy base. At 1 s a hand shakes the globe and snow swirls around them, they look up and smile. Warm fairy lights behind. Soft music box.',
        references: ['{photo}'],
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    tags: ['christmas', 'winter', 'snow globe', 'holiday'],
    slug: 'snow-globe-effect',
    seo: {
      title: 'Snow Globe Effect: Put Someone in a Snow Globe',
      description:
        'Put a tiny version of the person or pet in your photo inside a snow globe as a hand shakes it and snow swirls. A cozy 5-second clip for winter posts.',
      steps: howTo('Snow globe', 'Add a full-body photo of a person or a pet.'),
      faq: [
        {
          q: 'Is it good for Christmas posts?',
          a: 'Yes. It is a favourite for December cards and posts.',
        },
        {
          q: 'Can I add a name on the base?',
          a: 'Open it in Create and write the name for the base in quotes.',
        },
      ],
    },
  },
  {
    id: 'earth-zoom-out',
    name: 'Earth zoom out',
    summary: 'From your photo up to space',
    category: 'scale',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'A photo of a person outdoors.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.5', 'bytedance/seedance-2.0-mini', 'kwaivgi/kling-v3.0-pro'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'The camera starts close on {subject} and pulls straight up and away very fast: the street, the city, the coast, the clouds, then the whole Earth turning in black space, all in one smooth move. Rising whoosh and a deep calm tone at the end.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    trending: true,
    tags: ['zoom out', 'space', 'earth', 'google earth'],
    slug: 'earth-zoom-out-effect',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-earth-zoom-out-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-earth-zoom-out.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-earth-zoom-out.mp4',
      model: 'bytedance/seedance-2.0-mini',
    },
    seo: {
      title: 'Earth Zoom Out: From Your Photo to Space with AI',
      description:
        'Start on the person in your photo and pull up and away past the city and the clouds to the whole Earth in space. A 5-second earth zoom out effect.',
      steps: howTo('Earth zoom out', 'Add a photo taken outdoors.'),
      faq: [
        {
          q: 'Can it zoom out from any place?',
          a: 'Yes. Outdoor photos work best, so the move from street to city to space reads.',
        },
        {
          q: 'Can I zoom in instead?',
          a: 'Yes. Open it in Create and ask for a zoom in from space down to the photo.',
        },
      ],
    },
  },
  {
    id: 'security-cam',
    name: 'Security cam',
    summary: 'Caught on a security camera at night',
    category: 'footage',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'The animal or person who is caught on camera.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'a raccoon',
      },
      {
        key: 'action',
        kind: 'text',
        label: 'What they do',
        optional: true,
        placeholder: 'opens the fridge and steals a pizza',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.5', 'bytedance/seedance-2.0-mini', 'kwaivgi/kling-v3.0-pro'],
      needs: ['reference'],
      settings: {
        prompt:
          'Night footage from a fixed security camera high in a corner, black and white with an infrared glow, wide lens, a timestamp in the corner. {subject} from the reference picture {action}. Low frame rate, grainy, nobody else around. Faint room hum.',
        references: ['{photo}'],
        seconds: 5,
        aspectRatio: '16:9',
        audio: true,
      },
    },
    trending: true,
    tags: ['cctv', 'caught on camera', 'night vision', 'funny animals'],
    slug: 'ai-security-camera-video',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-security-cam-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-security-cam.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-security-cam.mp4',
      model: 'bytedance/seedance-2.0-mini',
    },
    seo: {
      title: 'AI Security Camera Video: Caught on CCTV',
      description:
        'Make a night security camera clip of a pet, an animal or a friend caught in the act, with infrared glow and a timestamp. A 5-second CCTV video.',
      steps: howTo('Security cam', 'Add a photo of who is caught and write what they do.'),
      faq: [
        {
          q: 'Will people think it is real?',
          a: 'Looptake adds an AI label to exports. Keep it clear that the clip is made with AI.',
        },
        {
          q: 'Which animals work best?',
          a: 'Raccoons, cats, dogs and bears doing human things get the most shares.',
        },
      ],
    },
  },
  {
    id: 'doorbell-cam',
    name: 'Doorbell cam',
    summary: 'Caught on a doorbell camera',
    category: 'footage',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'Who is at the door.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'a delivery cat',
      },
      {
        key: 'action',
        kind: 'text',
        label: 'What they do',
        optional: true,
        placeholder: 'rings the bell and does a little dance',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.5', 'bytedance/seedance-2.0-mini', 'kwaivgi/kling-v3.0-pro'],
      needs: ['reference'],
      settings: {
        prompt:
          'Doorbell camera footage: a fisheye view from a front door at night, a porch light, a timestamp in the corner. {subject} from the reference picture walks up the path and {action}. Slight compression, low frame rate. A tinny doorbell chime.',
        references: ['{photo}'],
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    trending: true,
    tags: ['ring cam', 'doorbell', 'porch', 'caught on camera'],
    slug: 'ai-doorbell-camera-video',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-doorbell-cam-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-doorbell-cam.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-doorbell-cam.mp4',
      model: 'bytedance/seedance-2.0-mini',
    },
    seo: {
      title: 'AI Doorbell Camera Video: Caught at the Door',
      description:
        'Make a fisheye doorbell camera clip of a pet, an animal or a friend at the door at night, with a timestamp and a chime. A 5-second doorbell cam video.',
      steps: howTo('Doorbell cam', 'Add a photo of who is at the door and write what they do.'),
      faq: [
        {
          q: 'Can I add a voice?',
          a: 'Yes. Write a line in quotes in Create and run it on a video model with dialogue.',
        },
        {
          q: 'Is it labelled as AI?',
          a: 'Exports carry an AI label so nobody mistakes it for real footage.',
        },
      ],
    },
  },
  {
    id: 'bodycam',
    name: 'Bodycam',
    summary: 'A shaky chest camera point of view',
    category: 'footage',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'Who or what the camera sees.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'a lost penguin',
      },
      {
        key: 'action',
        kind: 'text',
        label: 'What happens',
        optional: true,
        placeholder: 'waddles down a supermarket aisle',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.5', 'bytedance/seedance-2.0-mini', 'kwaivgi/kling-v3.0-pro'],
      needs: ['reference'],
      settings: {
        prompt:
          'Body camera footage from the chest of a person walking: fisheye lens, shaky walking motion, a timestamp in the corner. {subject} from the reference picture {action}, the person follows slowly. Radio static and footsteps.',
        references: ['{photo}'],
        seconds: 5,
        aspectRatio: '16:9',
        audio: true,
      },
    },
    tags: ['body camera', 'pov', 'police style', 'found footage'],
    slug: 'ai-bodycam-video',
    seo: {
      title: 'AI Bodycam Video: Shaky Chest-Camera Footage',
      description:
        'Make a shaky body camera clip that follows a pet, an animal or a character through a place, with a fisheye lens and a timestamp. A 5-second bodycam clip.',
      steps: howTo('Bodycam', 'Add a photo of the subject and write what happens.'),
      faq: [
        {
          q: 'Is it safe to post?',
          a: 'Keep it clearly fun and fictional. Exports carry an AI label.',
        },
        {
          q: 'Which body camera look is it?',
          a: 'A generic chest camera with a fisheye lens and a timestamp, no real agency marks.',
        },
      ],
    },
  },
  {
    id: 'found-footage',
    name: 'Found footage',
    summary: 'A shaky lost camcorder clip',
    category: 'footage',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'The scene or the thing that was filmed.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'a strange light in the woods',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.5', 'bytedance/seedance-2.0-mini', 'kwaivgi/kling-v3.0-pro'],
      needs: ['reference'],
      settings: {
        prompt:
          'Found footage on an old camcorder at night: shaky handheld, a weak torch beam, grainy low-light noise. The camera finds {subject} from the reference picture between the trees, holds on it for two seconds, then drops to the ground. Heavy breathing, twigs snap.',
        references: ['{photo}'],
        seconds: 5,
        aspectRatio: '16:9',
        audio: true,
      },
    },
    tags: ['horror', 'camcorder', 'lost tape', 'creepy'],
    slug: 'found-footage-effect',
    seo: {
      title: 'Found Footage Effect: Make a Lost Tape Clip with AI',
      description:
        'Make a creepy found footage clip on an old camcorder at night, with a shaky torch beam, grain and a camera that drops. A 5-second lost tape clip.',
      steps: howTo('Found footage', 'Add a photo of what the camera finds.'),
      faq: [
        {
          q: 'Is it good for horror shorts?',
          a: 'Yes. Chain several clips in a production for a full story.',
        },
        {
          q: 'Can I add a timestamp?',
          a: 'Open it in Create and pick the Night camcorder look.',
        },
      ],
    },
  },
  {
    id: 'street-interview',
    name: 'Street interview',
    summary: 'A street vox pop with a surprise answer',
    category: 'footage',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Who answers',
        hint: 'A person, a pet or a character.',
        optional: true,
      },
      {
        key: 'question',
        kind: 'text',
        label: 'The question',
        placeholder: 'What is the best thing about Mondays?',
      },
      {
        key: 'answer',
        kind: 'text',
        label: 'The answer',
        placeholder: 'There is nothing good about Mondays. I am a cat.',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.5', 'google/veo-3.1-fast'],
      needs: [],
      settings: {
        prompt:
          'A street interview filmed on a phone on a busy city pavement in the day. A hand holds a microphone toward a passer-by, who looks like the person in the reference picture if there is one. The interviewer asks: "{question}" The passer-by looks at the camera and answers: "{answer}" Natural city sounds, real voices.',
        references: ['{photo}'],
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    trending: true,
    tags: ['vox pop', 'interview', 'street', 'funny'],
    slug: 'ai-street-interview-generator',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-street-interview-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-street-interview.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-street-interview.mp4',
      model: 'bytedance/seedance-2.0-mini',
    },
    seo: {
      title: 'AI Street Interview Generator: Vox Pop Videos',
      description:
        'Make a street interview clip with a question and a surprise answer, filmed like a phone vox pop on a busy pavement with real voices. Free to try.',
      steps: howTo('Street interview', 'Write the question and the answer, and add a photo if you want.'),
      faq: [
        {
          q: 'Can the person in my photo answer?',
          a: 'Yes. Add the photo and the clip uses it as the person who answers.',
        },
        {
          q: 'Do the voices match the words?',
          a: 'Dialogue video models speak the lines in quotes. Keep each line short.',
        },
      ],
    },
  },
  {
    id: 'news-report',
    name: 'News report',
    summary: 'A TV news report with your headline',
    category: 'footage',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'The reporter',
        hint: 'A person or a character.',
        optional: true,
      },
      {
        key: 'headline',
        kind: 'text',
        label: 'What the news is',
        placeholder: 'A cat has been elected mayor of a small town',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.5', 'google/veo-3.1-fast'],
      needs: [],
      settings: {
        prompt:
          'A TV news report: a reporter in a smart coat, who looks like the person in the reference picture if there is one, stands outside a town hall with a microphone and speaks to the camera: "Breaking news. {headline}." A lower-third bar at the bottom, steady tripod shot, daylight. Clear voice, light wind.',
        references: ['{photo}'],
        seconds: 5,
        aspectRatio: '16:9',
        audio: true,
      },
    },
    trending: true,
    tags: ['breaking news', 'tv', 'reporter', 'funny news'],
    slug: 'ai-news-report-generator',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-news-report-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-news-report.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-news-report.mp4',
      model: 'bytedance/seedance-2.0-mini',
    },
    seo: {
      title: 'AI News Report Generator: Make a Fake News Clip',
      description:
        'Make a TV news report about anything: a reporter outside a town hall reads your headline to camera with a lower-third bar. A 5-second news clip.',
      steps: howTo('News report', 'Write the headline, and add a photo of the reporter if you want.'),
      faq: [
        {
          q: 'Is it clear the news is not real?',
          a: 'Use it for jokes and stories, not real events. Exports carry an AI label.',
        },
        {
          q: 'Can I use my own face as the reporter?',
          a: 'Yes. Add your photo as the reporter.',
        },
      ],
    },
  },
  {
    id: 'asmr-cut',
    name: 'ASMR cut',
    summary: 'A slow satisfying cut with crisp sound',
    category: 'footage',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'What is cut',
        hint: 'One object on a plain surface.',
        optional: true,
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'a glass kiwi',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.5', 'google/veo-3.1-fast'],
      needs: [],
      settings: {
        prompt:
          'A macro close-up on a wooden board: a sharp knife slowly slices through {subject}, the inside glows and the slices fall apart in perfect layers. Very crisp, close ASMR sound of each cut. Soft studio light, shallow focus.',
        references: ['{photo}'],
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    tags: ['asmr', 'satisfying', 'cutting', 'glass fruit'],
    slug: 'ai-asmr-video',
    seo: {
      title: 'AI ASMR Video: Satisfying Cutting Clips',
      description:
        'Make a satisfying ASMR clip of a knife slicing through glass fruit, lava or anything you name, with crisp close sound and macro light. 5 seconds.',
      steps: howTo('ASMR cut', 'Name what is cut, or add a photo of it.'),
      faq: [
        {
          q: 'Does it have real ASMR sound?',
          a: 'Sound models make the sound with the picture: each cut is crisp and close.',
        },
        {
          q: 'What objects work best?',
          a: 'Glass fruit, crystal, soap, ice and anything that looks soft or shiny.',
        },
      ],
    },
  },
  {
    id: 'character-vlog',
    name: 'Character vlog',
    summary: 'A selfie vlog by any character',
    category: 'footage',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'The character who films the vlog.',
      },
      {
        key: 'line',
        kind: 'text',
        label: 'What they say',
        placeholder: 'Day three of hiding from the rangers. They still have no idea.',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.5', 'google/veo-3.1-fast'],
      needs: ['reference'],
      settings: {
        prompt:
          'A selfie vlog filmed on a phone at arm’s length in a pine forest. The character from the reference picture looks into the camera and whispers: "{line}" They glance over their shoulder. Handheld, natural light. Birds and wind.',
        references: ['{photo}'],
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    tags: ['vlog', 'selfie', 'bigfoot', 'character'],
    slug: 'ai-character-vlog',
    seo: {
      title: 'AI Character Vlog: A Selfie Vlog by Any Character',
      description:
        'Make a selfie vlog where any character talks to the camera in the woods, the city or space. One picture of the character and one line. 5 seconds.',
      steps: howTo('Character vlog', 'Add a picture of the character and write their line.'),
      faq: [
        {
          q: 'Can I keep the same character in every episode?',
          a: 'Yes. Save it as an Element in Cast and use it every time.',
        },
        {
          q: 'Which places work?',
          a: 'Forests, cities, kitchens and space stations.',
        },
      ],
    },
  },
  {
    id: 'baby-podcast',
    name: 'Baby podcast',
    summary: 'Babies in big headphones talk shop',
    category: 'footage',
    output: 'video',
    inputs: [
      {
        key: 'topic',
        kind: 'text',
        label: 'What they talk about',
        placeholder: 'Nap time is a scam',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.5', 'google/veo-3.1-fast'],
      needs: [],
      settings: {
        prompt:
          'A cosy podcast studio: two babies in big headphones sit at a desk with microphones. One baby leans into the microphone and says: "{topic}, and here is why." The other baby nods slowly. Warm studio light, a neon sign behind. Clear baby voices.',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    tags: ['ai baby', 'podcast', 'funny', 'talking baby'],
    slug: 'ai-baby-podcast',
    seo: {
      title: 'AI Baby Podcast: Make Talking Baby Clips',
      description:
        'Make a funny podcast clip where two babies in big headphones talk about naps, snacks or bedtime. Write the topic and press Run. A 5-second clip.',
      steps: howTo('Baby podcast', 'Write what the babies talk about.'),
      faq: [
        {
          q: 'Are the babies real?',
          a: 'No. They are made with AI. Exports carry an AI label.',
        },
        {
          q: 'Can I make an episode?',
          a: 'Yes. Start a production and keep the same two babies in every shot.',
        },
      ],
    },
  },
  {
    id: 'history-pov',
    name: 'History POV',
    summary: 'You are there, at a moment in history',
    category: 'footage',
    output: 'video',
    inputs: [
      {
        key: 'moment',
        kind: 'text',
        label: 'Where and when',
        placeholder: 'Pompeii, one hour before the eruption',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.5', 'google/veo-3.1-fast'],
      needs: [],
      settings: {
        prompt:
          'A first-person point of view, a phone held in hand: {moment}. The camera walks through the street, people in period clothes pass by and look at the camera, a detail hints at what is about to happen. Handheld, natural light, real sounds of the place.',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    tags: ['pov', 'history', 'time travel', 'education'],
    slug: 'ai-history-pov-video',
    seo: {
      title: 'AI History POV: You Are There, Back in Time',
      description:
        'Make a first-person clip where you walk through a moment in history with a phone in hand: Pompeii, the moon landing or old Rome. Write it and press Run.',
      steps: howTo('History POV', 'Write the place and the time.'),
      faq: [
        {
          q: 'Is it historically correct?',
          a: 'It is a creative clip. Check the details before you use it to teach.',
        },
        {
          q: 'Can I make a series?',
          a: 'Yes. Make one clip per moment and join them in Create.',
        },
      ],
    },
  },
  {
    id: 'y2k-paparazzi',
    name: 'Y2K paparazzi',
    summary: 'Caught by flashing cameras, 2000s style',
    category: 'footage',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'A full-body photo.',
      },
      {
        key: 'subject',
        kind: 'text',
        label: 'Who or what is in it',
        optional: true,
        placeholder: 'the person',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.5', 'bytedance/seedance-2.0-mini', 'kwaivgi/kling-v3.0-pro'],
      needs: ['reference'],
      settings: {
        prompt:
          'The person from the reference picture walks out of a club at night in 2000s fashion. Dozens of camera flashes fire from both sides, they shield their eyes, then smile and pose. Shot on a 2000s digital point-and-shoot camera, hard flash, a little motion blur. Shutter clicks and shouting.',
        references: ['{photo}'],
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    tags: ['y2k', 'paparazzi', '2000s', 'flash'],
    slug: 'y2k-paparazzi-effect',
    seo: {
      title: 'Y2K Paparazzi Effect: Get Caught by the Flashes',
      description:
        'Walk out of a club in 2000s fashion while dozens of camera flashes fire around you. A 5-second Y2K paparazzi clip from one full-body photo.',
      steps: howTo('Y2K paparazzi', 'Add a full-body photo of yourself.'),
      faq: [
        {
          q: 'Does it keep my face?',
          a: 'A clear full-body photo in good light gives the closest match.',
        },
        {
          q: 'Can I pick the outfit?',
          a: 'Open it in Create and write the outfit in the prompt.',
        },
      ],
    },
  },
  {
    id: 'pet-job',
    name: 'Pet at work',
    summary: 'Your pet works a human job',
    category: 'footage',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'A photo of your pet.',
      },
      {
        key: 'job',
        kind: 'text',
        label: 'The job',
        optional: true,
        placeholder: 'a chef in a busy restaurant kitchen',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.5', 'bytedance/seedance-2.0-mini', 'kwaivgi/kling-v3.0-pro'],
      needs: ['reference'],
      settings: {
        prompt:
          'The pet from the reference picture works as {job}: it wears a tiny uniform, moves with skill and looks proud. At 3 s it looks at the camera and gives a small nod. Same fur colours and markings. Real light and sounds of the place.',
        references: ['{photo}'],
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    tags: ['cat chef', 'pets', 'funny animals', 'job'],
    slug: 'ai-pet-video-generator',
    seo: {
      title: 'AI Pet Video: Your Pet at a Human Job',
      description:
        'Make a clip of your own pet working a human job: chef, barista, pilot or cashier, in a tiny uniform. A 5-second funny pet video from one photo.',
      steps: howTo('Pet at work', 'Add a photo of your pet and write the job.'),
      faq: [
        {
          q: 'Will it look like my pet?',
          a: 'It keeps the fur colours and markings from your photo. A clear side-on photo helps.',
        },
        {
          q: 'Which jobs are the most fun?',
          a: 'Chef, barista, cashier and news reader get the most shares.',
        },
      ],
    },
  },
  {
    id: 'eye-portal',
    name: 'Eyes in portal',
    summary: 'Zoom into an eye and into another world',
    category: 'camera',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'A close portrait with clear eyes.',
      },
      {
        key: 'world',
        kind: 'text',
        label: 'The world inside',
        optional: true,
        placeholder: 'a glowing galaxy of stars',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.5', 'bytedance/seedance-2.0-mini', 'kwaivgi/kling-v3.0-pro'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'The camera starts on the face in the photo and pushes in fast to one eye, into the iris, the pupil fills the frame and the camera flies through it into {world}. One smooth continuous move. A rising whoosh.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    trending: true,
    tags: ['eyes in', 'eye zoom', 'portal', 'transition'],
    slug: 'eyes-in-portal-effect',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-eye-portal-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-eye-portal.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-eye-portal.mp4',
      model: 'bytedance/seedance-2.0-mini',
    },
    seo: {
      title: 'Eyes In Portal: Zoom Through an Eye with AI',
      description:
        'Push into an eye in your portrait and fly through the pupil into another world: space, an ocean or a city. A 5-second eyes in portal effect.',
      steps: howTo('Eyes in portal', 'Add a close portrait with clear eyes and write the world inside.'),
      faq: [
        {
          q: 'What photo works best?',
          a: 'A close, sharp portrait with open eyes and good light.',
        },
        {
          q: 'Is this a camera move too?',
          a: 'Yes. Pick Eyes in in the Camera row of the Director for any shot.',
        },
      ],
    },
  },
  {
    id: 'object-portal',
    name: 'Through-object transition',
    summary: 'Fly through an object into the next scene',
    category: 'camera',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'A photo with a keyhole, window or doorway.',
      },
      {
        key: 'next',
        kind: 'text',
        label: 'The next scene',
        optional: true,
        placeholder: 'a bright beach at sunset',
      },
    ],
    step: {
      tool: 'video',
      models: ['bytedance/seedance-2.5', 'bytedance/seedance-2.0-mini', 'kwaivgi/kling-v3.0-pro'],
      needs: ['first_frame'],
      settings: {
        prompt:
          'The camera starts on the scene in the photo and flies forward through a keyhole, window or doorway in it, the frame goes dark for a moment and the camera comes out into {next}. One smooth continuous move. Whoosh.',
        firstFrame: '{photo}',
        seconds: 5,
        aspectRatio: '9:16',
        audio: true,
      },
    },
    tags: ['through object', 'transition', 'keyhole', 'fpv'],
    slug: 'through-object-transition',
    seo: {
      title: 'Through-Object Transition: Fly Into the Next Scene',
      description:
        'Fly the camera through a keyhole, a window or a doorway in your photo and come out in the next scene. A 5-second through-object transition.',
      steps: howTo('Through-object transition', 'Add a photo with a keyhole, a window or a doorway.'),
      faq: [
        {
          q: 'How do I use it in an edit?',
          a: 'Put it between two scenes. The dark moment hides the cut.',
        },
        {
          q: 'Is this a camera move too?',
          a: 'Yes. Pick Through object in the Camera row of the Director.',
        },
      ],
    },
  },
];
