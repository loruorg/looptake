/**
 * One-click apps: each a small pipeline of Lab steps (at most eight), run as one Lab chain, so the
 * usage, retries, cancel and refunds of a run apply to every step. `POST /apps/{id}/runs` fills
 * the `{key}` slots of each step from the inputs; `from` passes an earlier step's output on.
 *
 * An app whose step needs a model this instance does not serve (see `needs`) is hidden, with the
 * reason, until a provider serves one. Nothing here says which models are available.
 */
import type { PresetApp } from './presets';

/** The steps of an app's page: open it, add the inputs, run. */
function howTo(name: string, add: string): readonly string[] {
  return [`Open Apps and pick ${name}.`, add, 'Press Run, then download the result or open it in Create.'];
}

export const APPS: readonly PresetApp[] = [
  {
    id: 'character-in-your-footage',
    name: 'Character in your footage',
    summary: 'Put a character into your own phone video',
    category: 'characters',
    output: 'video',
    inputs: [
      {
        key: 'clip',
        kind: 'video',
        label: 'Your clip',
        hint: 'A phone clip of 5 to 15 seconds with empty space where the character goes. Its sound is kept.',
      },
      {
        key: 'character',
        kind: 'character',
        label: 'Character',
        hint: 'The character sheet from Cast, or one clear picture.',
      },
      {
        key: 'placement',
        kind: 'text',
        label: 'Where it goes',
        optional: true,
        placeholder: 'on the table next to the cup',
      },
      {
        key: 'action',
        kind: 'text',
        label: 'What it does',
        optional: true,
        placeholder: 'waves at the camera, then sips from the cup',
      },
    ],
    steps: [
      {
        tool: 'video',
        models: ['bytedance/seedance-2.5'],
        needs: ['video', 'reference'],
        settings: {
          prompt:
            '@Video1 is the phone clip and @Image1 is the character. Keep the camera movement, people, lighting and sound of @Video1 unchanged. Add the character from @Image1 as a 30 cm tall chibi {placement}, lit by the same light and casting a real shadow. At 0-3 s it {action}. At 3-6 s it looks at the camera and smiles. Change nothing else.',
          references: ['{clip}', '{character}'],
          seconds: 6,
          aspectRatio: '9:16',
          audio: true,
        },
      },
    ],
    trending: true,
    tags: ['chibi', 'anime character in real life', 'ai chan', 'mixed reality'],
    slug: 'character-in-your-footage',
    seo: {
      title: 'Put a Character into Your Own Video with AI',
      description:
        'Add an anime or cartoon character into your own phone video. The camera, people, light and sound stay as they are. Made for the chibi in real life trend.',
      steps: howTo('Character in your footage', 'Add your phone clip, pick a character from Cast and say what it does.'),
      faq: [
        {
          q: 'Does my video change?',
          a: 'No. The prompt keeps your camera movement, people, light and sound. Only the character is added.',
        },
        {
          q: 'Can I use a fan character?',
          a: 'Use your own characters, or label fan characters as fan art, not affiliated.',
        },
      ],
    },
  },
  {
    id: 'character-sheet',
    name: 'Character sheet',
    summary: 'Front, back and close-up views of one character',
    category: 'characters',
    output: 'image',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo or sketch',
        hint: 'A clear picture of the character, if you have one.',
        optional: true,
      },
      {
        key: 'description',
        kind: 'text',
        label: 'Who they are',
        placeholder: 'a cheerful courier in a yellow raincoat with a green backpack',
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['google/gemini-3-pro-image', 'bytedance-seed/seedream-5-0-pro', 'openai/gpt-image-2'],
        settings: {
          prompt:
            'A character reference sheet: one horizontal image with four equal panels on a plain mid-grey background. Full body front, full body back, three-quarter view, and a 2-head-tall chibi version. The same character in every panel, same outfit, hair and colours, soft even studio light, no text. Character: {description}. If there is a reference picture, keep its face and design.',
          references: ['{photo}'],
          aspectRatio: '16:9',
        },
      },
    ],
    trending: true,
    tags: ['turnaround', 'character design', 'reference sheet', 'consistent character'],
    slug: 'ai-character-sheet-generator',
    seo: {
      title: 'AI Character Sheet Generator: Turnaround in One Click',
      description:
        'Make a character turnaround sheet from a picture or a description: front, back, three-quarter and chibi views on one clean sheet. Save it to Cast.',
      steps: howTo('Character sheet', 'Add a picture of the character or describe them.'),
      faq: [
        {
          q: 'Why make a character sheet?',
          a: 'A sheet keeps a character the same from shot to shot. Save it as an Element in Cast and use it in every clip.',
        },
        {
          q: 'Can I start from a sketch?',
          a: 'Yes. Add the sketch as the picture and describe the colours.',
        },
      ],
    },
  },
  {
    id: 'mascot',
    name: 'Mascot',
    summary: 'A brand mascot with a turnaround sheet',
    category: 'characters',
    output: 'image',
    inputs: [
      {
        key: 'brand',
        kind: 'text',
        label: 'Brand name',
        placeholder: 'Trailhead Coffee',
      },
      {
        key: 'what',
        kind: 'text',
        label: 'What the brand does',
        placeholder: 'roasts coffee for hikers',
      },
      {
        key: 'style',
        kind: 'choice',
        label: 'Style',
        options: [
          {
            value: 'a soft 3D animated style',
            label: '3D animated',
          },
          {
            value: 'a flat 2D cartoon style with bold outlines',
            label: '2D cartoon',
          },
          {
            value: 'a cute kawaii style',
            label: 'Kawaii',
          },
          {
            value: 'a friendly plush toy style',
            label: 'Plush',
          },
        ],
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['openai/gpt-image-2', 'google/gemini-3-pro-image'],
        settings: {
          prompt:
            'A mascot for {brand}, a brand that {what}: an original friendly character in {style}, with one clear idea that links it to the brand. A character sheet on a plain light background: front, back, three-quarter view and three expressions (happy, surprised, thinking). Same design in every view. No text, no logos.',
          aspectRatio: '16:9',
        },
      },
    ],
    tags: ['brand mascot', 'character', 'logo character', 'branding'],
    slug: 'ai-mascot-generator',
    seo: {
      title: 'AI Mascot Generator: Design a Brand Mascot',
      description:
        'Design an original brand mascot from your brand name and what you do, with front, back and side views and three expressions on one sheet.',
      steps: howTo('Mascot', 'Write the brand name and what it does, then pick a style.'),
      faq: [
        {
          q: 'Is the mascot original?',
          a: 'It is made new for your brief. Check it against marks in your market before you register it.',
        },
        {
          q: 'Can I animate the mascot?',
          a: 'Yes. Save the sheet in Cast and use it in any video.',
        },
      ],
    },
  },
  {
    id: 'photodump',
    name: 'Photodump',
    summary: 'A 16-photo camera roll of one character',
    category: 'fun',
    output: 'image',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo of the person',
        hint: 'A clear photo of one face.',
      },
      {
        key: 'vibe',
        kind: 'choice',
        label: 'Vibe',
        options: [
          {
            value: 'a weekend in the city: cafés, streets, a rooftop at night',
            label: 'City weekend',
          },
          {
            value: 'a summer trip: beach, boat, ice cream, sunset',
            label: 'Summer trip',
          },
          {
            value: 'a cozy week at home: books, cooking, rain on the window',
            label: 'Cozy week',
          },
          {
            value: 'a concert night: crowd, lights, friends, a late snack',
            label: 'Concert night',
          },
        ],
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['bytedance-seed/seedream-4.5', 'openai/gpt-image-2'],
        needs: ['reference'],
        settings: {
          prompt:
            'A casual camera-roll photo dump of the person in the reference photo, {vibe}. Eight different phone photos: selfies, candid shots, details and places, the same person in each, natural phone light, mixed framing. Daytime set.',
          references: ['{photo}'],
          count: 8,
          aspectRatio: '3:4',
        },
      },
      {
        tool: 'image',
        models: ['bytedance-seed/seedream-4.5', 'openai/gpt-image-2'],
        needs: ['reference'],
        settings: {
          prompt:
            'A casual camera-roll photo dump of the person in the reference photo, {vibe}. Eight different phone photos: selfies, candid shots, details and places, the same person in each, flash and night light, mixed framing. Evening set.',
          references: ['{photo}'],
          count: 8,
          aspectRatio: '3:4',
        },
      },
    ],
    trending: true,
    tags: ['photo dump', 'instagram carousel', 'camera roll', 'ai influencer'],
    slug: 'ai-photo-dump-generator',
    seo: {
      title: 'AI Photo Dump Generator: 16 Photos of One Person',
      description:
        'Make a 16-photo camera roll of one person from one selfie: a city weekend, a summer trip or a cozy week, the same face in every shot. Ready for a carousel.',
      steps: howTo('Photodump', 'Add a clear photo of one face and pick a vibe.'),
      faq: [
        {
          q: 'Is it the same person in every photo?',
          a: 'Yes. Every photo uses your photo as the reference, so the face stays the same.',
        },
        {
          q: 'How many photos do I get?',
          a: 'Sixteen: eight daytime and eight evening photos.',
        },
      ],
    },
  },
  {
    id: 'character-swap',
    name: 'Character swap',
    summary: 'Swap the person in a clip for a character',
    category: 'characters',
    output: 'video',
    inputs: [
      {
        key: 'clip',
        kind: 'video',
        label: 'Your clip',
        hint: 'An MP4, MOV or WebM up to 30 seconds.',
      },
      {
        key: 'character',
        kind: 'character',
        label: 'Character',
        hint: 'A full-body picture of the character, plain background.',
      },
    ],
    steps: [
      {
        tool: 'remix',
        models: ['alibaba/wan-3.0', 'bytedance/seedance-2.0-mini'],
        settings: {
          sourceVideoUrl: '{clip}',
          references: ['{character}'],
          mode: 'swap',
          prompt:
            'Replace the main person in the clip with the character in the picture. Keep the motion, the camera and the background.',
        },
      },
    ],
    tags: ['replace person in video', 'character replacement', 'swap'],
    slug: 'ai-character-swap',
    seo: {
      title: 'AI Character Swap: Replace the Person in a Video',
      description:
        'Replace the person in your clip with any character from a picture. The motion, camera and background stay the same. Upload a clip and a character.',
      steps: howTo('Character swap', 'Add your clip and a full-body picture of the character.'),
      faq: [
        {
          q: 'Does the motion stay the same?',
          a: 'Yes. The character does what the person did, with the same camera and background.',
        },
        {
          q: 'Can I swap a real person?',
          a: 'Only with their consent. For faces, use Face swap, which asks you to confirm it.',
        },
      ],
    },
  },
  {
    id: 'motion-transfer',
    name: 'Motion transfer',
    summary: 'Your character performs the moves in a clip',
    category: 'characters',
    output: 'video',
    inputs: [
      {
        key: 'clip',
        kind: 'video',
        label: 'Your clip',
        hint: 'A clip of one person moving: a dance, a walk, a gesture.',
      },
      {
        key: 'character',
        kind: 'character',
        label: 'Character',
        hint: 'A full-body picture of the character.',
      },
      {
        key: 'direction',
        kind: 'text',
        label: 'Direction',
        optional: true,
        placeholder: 'a sunlit kitchen behind them',
      },
    ],
    steps: [
      {
        tool: 'remix',
        models: ['alibaba/wan-3.0', 'bytedance/seedance-2.0-mini'],
        settings: {
          sourceVideoUrl: '{clip}',
          references: ['{character}'],
          mode: 'motion',
          prompt: '{direction}',
        },
      },
    ],
    trending: true,
    tags: ['dance', 'motion control', 'animate character', 'trend dance'],
    slug: 'ai-motion-transfer',
    seo: {
      title: 'AI Motion Transfer: Make Any Character Dance',
      description:
        'Make the character in your picture do the moves from any clip: a dance, a walk or a trend. Upload a clip of the moves and one full-body picture.',
      steps: howTo('Motion transfer', 'Add a clip of the moves and a full-body picture of the character.'),
      faq: [
        {
          q: 'What clips work best?',
          a: 'One person, full body in frame, on a plain background, with clear moves.',
        },
        {
          q: 'Is the sound kept?',
          a: 'Yes. The clip keeps its sound.',
        },
      ],
    },
  },
  {
    id: 'avatar-for-socials',
    name: 'Social avatar',
    summary: 'A profile picture in a new style',
    category: 'characters',
    output: 'image',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Selfie',
      },
      {
        key: 'style',
        kind: 'choice',
        label: 'Style',
        options: [
          {
            value: 'a soft 3D animated character',
            label: '3D character',
          },
          {
            value: 'a flat vector illustration with bold colours',
            label: 'Flat vector',
          },
          {
            value: 'a hand-painted anime portrait',
            label: 'Anime',
          },
          {
            value: 'a pixel art portrait',
            label: 'Pixel art',
          },
        ],
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['google/gemini-3-pro-image', 'bytedance-seed/seedream-5-0-pro', 'openai/gpt-image-2'],
        needs: ['reference'],
        settings: {
          prompt:
            'A square profile picture of the person in the reference photo as {style}. Head and shoulders, centred, a plain colourful background, friendly expression, the same face shape, hair and features.',
          references: ['{photo}'],
          aspectRatio: '1:1',
        },
      },
    ],
    tags: ['profile picture', 'pfp', 'avatar', 'discord'],
    slug: 'ai-avatar-generator',
    seo: {
      title: 'AI Avatar Generator: A New Profile Picture',
      description:
        'Turn a selfie into a profile picture as a 3D character, a flat vector, an anime portrait or pixel art. Square, centred and ready for every app.',
      steps: howTo('Social avatar', 'Add a selfie and pick a style.'),
      faq: [
        {
          q: 'Can I use it on any platform?',
          a: 'Yes. It is a square image that fits every profile picture slot.',
        },
        {
          q: 'Does it look like me?',
          a: 'It keeps your face shape, hair and features in the new style.',
        },
      ],
    },
  },
  {
    id: 'pet-portrait',
    name: 'Pet portrait',
    summary: 'Your pet as a royal oil painting and more',
    category: 'characters',
    output: 'image',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo of your pet',
      },
      {
        key: 'style',
        kind: 'choice',
        label: 'Style',
        options: [
          {
            value: 'a royal oil painting in a gold frame, wearing a velvet cape and a crown',
            label: 'Royal painting',
          },
          {
            value: 'a cosy watercolour illustration',
            label: 'Watercolour',
          },
          {
            value: 'an astronaut in a space suit on the moon',
            label: 'Astronaut',
          },
          {
            value: 'a superhero with a cape over a city',
            label: 'Superhero',
          },
        ],
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['google/gemini-3-pro-image', 'bytedance-seed/seedream-5-0-pro', 'openai/gpt-image-2'],
        needs: ['reference'],
        settings: {
          prompt:
            'A portrait of the pet in the reference photo as {style}. The same fur colours, markings and face. High detail, centred.',
          references: ['{photo}'],
          aspectRatio: '4:5',
        },
      },
    ],
    tags: ['pet', 'dog portrait', 'cat portrait', 'royal pet'],
    slug: 'ai-pet-portrait',
    seo: {
      title: 'AI Pet Portrait: Your Pet as a Royal Painting',
      description:
        'Turn a photo of your pet into a royal oil painting, a watercolour, an astronaut or a superhero, with the same fur and face. A gift idea in one click.',
      steps: howTo('Pet portrait', 'Add a clear photo of your pet and pick a style.'),
      faq: [
        {
          q: 'Will it look like my pet?',
          a: 'It keeps the fur colours, markings and face from your photo.',
        },
        {
          q: 'Can I print it?',
          a: 'Yes. It is a 4:5 picture. Run Upscale for a large print.',
        },
      ],
    },
  },
  {
    id: 'click-to-ad',
    name: 'Click to ad',
    summary: 'A product ad from a product page link',
    category: 'ads',
    output: 'video',
    inputs: [
      {
        key: 'url',
        kind: 'url',
        label: 'Product page',
        hint: 'The page of one product in your shop.',
        placeholder: 'https://shop.example/products/trail-bottle',
      },
      {
        key: 'style',
        kind: 'choice',
        label: 'Style',
        options: [
          {
            value: 'a premium studio ad',
            label: 'Studio',
          },
          {
            value: 'a lively outdoor lifestyle ad',
            label: 'Lifestyle',
          },
          {
            value: 'a bold fast-cut social ad',
            label: 'Bold',
          },
        ],
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['google/gemini-3-pro-image', 'bytedance-seed/seedream-5-0-pro', 'openai/gpt-image-2'],
        settings: {
          prompt:
            'A hero product photo for {style}: {pageTitle}. {pageSummary} The product from the reference picture, same shape, colours and label, centred on a clean surface with soft light and a simple background that suits it.',
          references: ['{pageImage}'],
          aspectRatio: '9:16',
        },
      },
      {
        tool: 'video',
        from: [1],
        models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'bytedance/seedance-2.0-mini'],
        needs: ['first_frame'],
        settings: {
          prompt:
            'A 5-second {style} for {pageTitle}. The camera moves slowly around the product, light glides over it, small details show its quality, and the final frame holds on the product. Upbeat music.',
          seconds: 5,
          aspectRatio: '9:16',
          audio: true,
        },
      },
    ],
    prepare: 'page',
    trending: true,
    tags: ['url to video', 'product page', 'ecommerce ad', 'shopify'],
    slug: 'url-to-video-ad',
    seo: {
      title: 'URL to Video Ad: Turn a Product Link into an Ad',
      description:
        'Paste a product page link and get a vertical video ad. Looptake reads the page, makes a hero shot of the product and animates it into a 5-second ad.',
      steps: howTo('Click to ad', 'Paste the link of a product page and pick a style.'),
      faq: [
        {
          q: 'What does it read from the page?',
          a: 'The product name, the short description and the main picture.',
        },
        {
          q: 'Can I edit the ad after?',
          a: 'Yes. Open the result in Create to change the shot or run it longer.',
        },
      ],
    },
  },
  {
    id: 'ad-remake',
    name: 'Ad remake',
    summary: 'Your product in a reference ad',
    category: 'ads',
    output: 'video',
    inputs: [
      {
        key: 'clip',
        kind: 'video',
        label: 'Your clip',
        hint: 'The reference ad, up to 30 seconds.',
      },
      {
        key: 'product',
        kind: 'product',
        label: 'Your product',
        hint: 'A clear photo on a plain background.',
      },
      {
        key: 'what',
        kind: 'text',
        label: 'What to swap',
        placeholder: 'the bottle in the ad',
      },
    ],
    steps: [
      {
        tool: 'remix',
        models: ['alibaba/wan-3.0', 'bytedance/seedance-2.0-mini'],
        settings: {
          sourceVideoUrl: '{clip}',
          references: ['{product}'],
          mode: 'swap',
          prompt:
            'Replace {what} with the product in the picture. Keep the camera, the motion, the people and the timing of the ad.',
        },
      },
    ],
    tags: ['ad remake', 'swap product', 'competitor ad', 'ad template'],
    slug: 'ai-ad-remake',
    seo: {
      title: 'AI Ad Remake: Put Your Product into Any Ad',
      description:
        'Take a reference ad and swap its product for yours. The camera, motion, people and timing stay the same. Upload the ad and one product photo.',
      steps: howTo('Ad remake', 'Add the reference ad, a photo of your product and what to swap.'),
      faq: [
        {
          q: 'Can I use any ad as a reference?',
          a: 'Use ads you have the right to adapt. The result keeps their structure with your product.',
        },
        {
          q: 'Does it keep the timing?',
          a: 'Yes. The motion and the cuts of the ad stay the same.',
        },
      ],
    },
  },
  {
    id: 'product-placement',
    name: 'Product placement',
    summary: 'Put your product into any scene',
    category: 'ads',
    output: 'image',
    inputs: [
      {
        key: 'scene',
        kind: 'image',
        label: 'Scene',
        hint: 'The photo the product goes into.',
      },
      {
        key: 'product',
        kind: 'product',
        label: 'Product',
        hint: 'A clear photo on a plain background.',
      },
      {
        key: 'where',
        kind: 'text',
        label: 'Where it goes',
        optional: true,
        placeholder: 'on the table in the front of the frame',
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['google/gemini-3-pro-image', 'bytedance-seed/seedream-5-0-pro', 'openai/gpt-image-2'],
        needs: ['reference'],
        settings: {
          prompt:
            'Place the product from the second reference picture into the scene from the first reference picture, {where}. Same product shape, colours and label. Match the light, shadows, perspective and grain of the scene so it looks real. Change nothing else in the scene.',
          references: ['{scene}', '{product}'],
          aspectRatio: '4:5',
        },
      },
    ],
    tags: ['place product', 'composite', 'lifestyle photo', 'mockup'],
    slug: 'ai-product-placement',
    seo: {
      title: 'AI Product Placement: Put Your Product in Any Photo',
      description:
        'Place your product into any scene photo with matched light, shadows and perspective. Upload the scene and the product, and say where it goes.',
      steps: howTo('Product placement', 'Add the scene photo, the product photo and where it goes.'),
      faq: [
        {
          q: 'Does the scene change?',
          a: 'No. The prompt keeps the scene and only adds the product with matching light.',
        },
        {
          q: 'Which photos work best?',
          a: 'A scene with a clear free surface and a product photo on a plain background.',
        },
      ],
    },
  },
  {
    id: 'packshot',
    name: 'Packshot',
    summary: 'A clean studio packshot of your product',
    category: 'ads',
    output: 'image',
    inputs: [
      {
        key: 'product',
        kind: 'product',
        label: 'Product',
        hint: 'Any photo of the product.',
      },
      {
        key: 'backdrop',
        kind: 'choice',
        label: 'Backdrop',
        options: [
          {
            value: 'a seamless white backdrop',
            label: 'White',
          },
          {
            value: 'a soft pastel colour backdrop that suits the product',
            label: 'Pastel',
          },
          {
            value: 'a dark stone surface with a soft rim light',
            label: 'Dark stone',
          },
        ],
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['google/gemini-3-pro-image', 'bytedance-seed/seedream-5-0-pro', 'openai/gpt-image-2'],
        needs: ['reference'],
        settings: {
          prompt:
            'A professional studio packshot of the product in the reference picture on {backdrop}. Same shape, colours and label. Centred, soft key light, gentle shadow under the product, crisp detail.',
          references: ['{product}'],
          aspectRatio: '1:1',
        },
      },
    ],
    tags: ['product photo', 'ecommerce', 'white background', 'amazon'],
    slug: 'ai-product-photo',
    seo: {
      title: 'AI Product Photo: A Clean Packshot in One Click',
      description:
        'Turn any product photo into a clean studio packshot on white, pastel or dark stone, with soft light and a gentle shadow. Ready for your shop.',
      steps: howTo('Packshot', 'Add any photo of the product and pick a backdrop.'),
      faq: [
        {
          q: 'Does it keep my label?',
          a: 'It keeps the shape, colours and label. Check small text before you publish.',
        },
        {
          q: 'Which size is it?',
          a: 'A square 1:1 image, the size most shops ask for.',
        },
      ],
    },
  },
  {
    id: 'macro-product',
    name: 'Macro product',
    summary: 'A macro detail shot of your product',
    category: 'ads',
    output: 'video',
    inputs: [
      {
        key: 'product',
        kind: 'product',
        label: 'Product',
        hint: 'A clear photo of the product.',
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['google/gemini-3-pro-image', 'bytedance-seed/seedream-5-0-pro', 'openai/gpt-image-2'],
        needs: ['reference'],
        settings: {
          prompt:
            'An extreme macro close-up of the product in the reference picture: the texture of its surface, a small detail of its design, drops of water catching the light, very shallow focus, dark background.',
          references: ['{product}'],
          aspectRatio: '9:16',
        },
      },
      {
        tool: 'video',
        from: [1],
        models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'bytedance/seedance-2.0-mini'],
        needs: ['first_frame'],
        director: {
          moves: ['slider'],
        },
        settings: {
          prompt: 'The macro detail stays sharp, light glides slowly across the surface, a water drop runs down.',
          seconds: 5,
          aspectRatio: '9:16',
          audio: false,
        },
      },
    ],
    tags: ['macro', 'detail shot', 'texture', 'b-roll'],
    slug: 'macro-product-video',
    seo: {
      title: 'Macro Product Video: Detail Shots with AI',
      description:
        'Make a macro product video from one photo: an extreme close-up of the texture with light gliding across it. Five seconds of premium b-roll for ads.',
      steps: howTo('Macro product', 'Add a clear photo of the product.'),
      faq: [
        {
          q: 'What is a macro product shot?',
          a: 'An extreme close-up that shows texture and detail. It makes a product feel premium.',
        },
        {
          q: 'Can I use it in an ad?',
          a: 'Yes. Join it with other shots in Create or in a production.',
        },
      ],
    },
  },
  {
    id: 'giant-product-ad',
    name: 'Giant product',
    summary: 'Your product towers over a city, as an ad',
    category: 'ads',
    output: 'video',
    inputs: [
      {
        key: 'product',
        kind: 'product',
        label: 'Product',
        hint: 'A clear photo on a plain background.',
      },
      {
        key: 'city',
        kind: 'text',
        label: 'Where',
        optional: true,
        placeholder: 'a busy city square at golden hour',
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['google/gemini-3-pro-image', 'bytedance-seed/seedream-5-0-pro', 'openai/gpt-image-2'],
        needs: ['reference'],
        settings: {
          prompt:
            'The product from the reference picture, giant, 50 metres tall, standing in {city}. Same shape, colours and label. Tiny people and cars around it, a low wide view from the street.',
          references: ['{product}'],
          aspectRatio: '9:16',
        },
      },
      {
        tool: 'video',
        from: [1],
        models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'bytedance/seedance-2.0-mini'],
        needs: ['first_frame'],
        director: {
          moves: ['crane-up'],
        },
        settings: {
          prompt:
            'People stop and look up at the giant product. Birds fly past it. The final frame shows the whole product against the sky.',
          seconds: 5,
          aspectRatio: '9:16',
          audio: true,
        },
      },
    ],
    tags: ['giant product', 'cgi ad', 'fake out of home', 'foog'],
    slug: 'giant-product-ad',
    seo: {
      title: 'Giant Product Ad: CGI-Style Ads from One Photo',
      description:
        'Make a CGI-style ad where your product stands 50 metres tall in a city square and the camera cranes up. From one product photo to a 5-second ad.',
      steps: howTo('Giant product', 'Add a product photo and say where it stands.'),
      faq: [
        {
          q: 'What is a fake out of home ad?',
          a: 'A CGI-style clip of a product in a real place at a huge size. It gets attention on social.',
        },
        {
          q: 'Is it labelled as AI?',
          a: 'Yes. Exports carry an AI label.',
        },
      ],
    },
  },
  {
    id: 'billboard-ad',
    name: 'Billboard ad',
    summary: 'Your product on a city billboard',
    category: 'ads',
    output: 'video',
    inputs: [
      {
        key: 'product',
        kind: 'product',
        label: 'Product',
        hint: 'A clear photo on a plain background.',
      },
      {
        key: 'headline',
        kind: 'text',
        label: 'Headline',
        placeholder: 'Cold all day.',
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['openai/gpt-image-2', 'google/gemini-3-pro-image'],
        needs: ['reference'],
        settings: {
          prompt:
            'A large billboard on a building in a city street at dusk. The billboard shows the product from the reference picture with the headline "{headline}" in clean bold letters. People walk below, car lights blur past.',
          references: ['{product}'],
          aspectRatio: '9:16',
        },
      },
      {
        tool: 'video',
        from: [1],
        models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'bytedance/seedance-2.0-mini'],
        needs: ['first_frame'],
        director: {
          moves: ['push-in'],
        },
        settings: {
          prompt: 'Traffic passes below the billboard, people walk by, the billboard lights flicker on as dusk falls.',
          seconds: 5,
          aspectRatio: '9:16',
          audio: true,
        },
      },
    ],
    tags: ['billboard', 'mockup', 'out of home', 'ad'],
    slug: 'billboard-mockup-video',
    seo: {
      title: 'Billboard Ad Mockup: Your Product on a Billboard',
      description:
        'Put your product and headline on a city billboard at dusk and animate it with traffic and people. A billboard mockup video from one product photo.',
      steps: howTo('Billboard ad', 'Add a product photo and write a short headline.'),
      faq: [
        {
          q: 'Can I write any headline?',
          a: 'Short headlines of two to five words render best.',
        },
        {
          q: 'Is this a real billboard?',
          a: 'No. It is a mockup made with AI, for pitches and social posts.',
        },
      ],
    },
  },
  {
    id: 'ugc-review',
    name: 'UGC review',
    summary: 'A creator reviews your product to camera',
    category: 'ads',
    output: 'video',
    inputs: [
      {
        key: 'product',
        kind: 'product',
        label: 'Product',
        hint: 'A clear photo of the product.',
      },
      {
        key: 'line',
        kind: 'text',
        label: 'What they say',
        placeholder: 'I did not think a bottle could change my mornings, but this one keeps coffee hot till lunch.',
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['google/gemini-3-pro-image', 'bytedance-seed/seedream-5-0-pro', 'openai/gpt-image-2'],
        needs: ['reference'],
        settings: {
          prompt:
            'A friendly creator in their kitchen holds the product from the reference picture toward a phone camera, selfie view, natural window light, real skin.',
          references: ['{product}'],
          aspectRatio: '9:16',
        },
      },
      {
        tool: 'video',
        from: [1],
        models: ['bytedance/seedance-2.5', 'google/veo-3.1-fast'],
        needs: ['first_frame'],
        settings: {
          prompt:
            'Handheld selfie video. The creator holds the product up to the camera and says: "{line}" Natural pauses, real kitchen sounds.',
          seconds: 8,
          aspectRatio: '9:16',
          audio: true,
        },
      },
    ],
    trending: true,
    tags: ['ugc', 'testimonial', 'review', 'tiktok shop'],
    slug: 'ai-ugc-video-generator',
    seo: {
      title: 'AI UGC Video Generator: Product Reviews to Camera',
      description:
        'Make a UGC-style product review: a creator holds your product to a phone camera and says your line in a real kitchen. An 8-second vertical clip.',
      steps: howTo('UGC review', 'Add a product photo and write what the creator says.'),
      faq: [
        {
          q: 'Is the creator a real person?',
          a: 'No. The creator is made with AI and exports carry an AI label.',
        },
        {
          q: 'How long can the line be?',
          a: 'About 20 words fit in 8 seconds.',
        },
      ],
    },
  },
  {
    id: 'unboxing',
    name: 'Unboxing',
    summary: 'Hands unbox your product',
    category: 'ads',
    output: 'video',
    inputs: [
      {
        key: 'product',
        kind: 'product',
        label: 'Product',
        hint: 'A clear photo of the product.',
      },
    ],
    steps: [
      {
        tool: 'video',
        models: ['bytedance/seedance-2.5', 'bytedance/seedance-2.0-mini', 'kwaivgi/kling-v3.0-pro'],
        needs: ['reference'],
        settings: {
          prompt:
            'Top-down view of a wooden table. Two hands open a plain box, lift the tissue paper and take out the product from the reference picture, turn it in the light and set it down. Crisp paper and box sounds.',
          references: ['{product}'],
          seconds: 6,
          aspectRatio: '9:16',
          audio: true,
        },
      },
    ],
    tags: ['unboxing', 'asmr', 'hands', 'product'],
    slug: 'ai-unboxing-video',
    seo: {
      title: 'AI Unboxing Video: Hands Unbox Your Product',
      description:
        'Make an unboxing clip from one product photo: two hands open a box, lift the tissue and show the product in the light, with crisp paper sounds.',
      steps: howTo('Unboxing', 'Add a clear photo of the product.'),
      faq: [
        {
          q: 'Does it keep the product design?',
          a: 'It keeps the shape and colours from your photo. Check the label in the take.',
        },
        {
          q: 'Can I add my box design?',
          a: 'Add a photo of your box in Create as a second reference.',
        },
      ],
    },
  },
  {
    id: 'product-360',
    name: 'Product 360',
    summary: 'A turntable spin of your product',
    category: 'ads',
    output: 'video',
    inputs: [
      {
        key: 'product',
        kind: 'product',
        label: 'Product',
        hint: 'A clear photo on a plain background.',
      },
    ],
    steps: [
      {
        tool: 'video',
        models: ['kwaivgi/kling-v3.0-pro', 'bytedance/seedance-2.5', 'bytedance/seedance-2.0-mini'],
        needs: ['first_frame'],
        director: {
          moves: ['lazy-susan'],
        },
        settings: {
          prompt: 'The product from the photo on a plain studio turntable.',
          firstFrame: '{product}',
          seconds: 5,
          aspectRatio: '1:1',
          audio: false,
        },
      },
    ],
    tags: ['360 spin', 'turntable', 'product video', 'ecommerce'],
    slug: 'product-360-video',
    seo: {
      title: 'Product 360 Video: Spin Your Product from One Photo',
      description:
        'Turn one product photo into a 360 turntable spin with fixed studio light. A square 5-second product video for shops and marketplaces.',
      steps: howTo('Product 360', 'Add a product photo on a plain background.'),
      faq: [
        {
          q: 'Does it see the back of the product?',
          a: 'The model guesses the sides it cannot see. A simple shape works best.',
        },
        {
          q: 'Which size is it?',
          a: 'A square clip, the size most shops show.',
        },
      ],
    },
  },
  {
    id: 'poster',
    name: 'Poster',
    summary: 'A poster with your title and art',
    category: 'ads',
    output: 'image',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'A photo to build the poster around.',
        optional: true,
      },
      {
        key: 'title',
        kind: 'text',
        label: 'Title',
        placeholder: 'SUMMER NIGHTS',
      },
      {
        key: 'details',
        kind: 'text',
        label: 'Small text',
        optional: true,
        placeholder: 'July 12, Riverside Park',
      },
      {
        key: 'style',
        kind: 'choice',
        label: 'Style',
        options: [
          {
            value: 'a bold Swiss grid design with big type',
            label: 'Swiss bold',
          },
          {
            value: 'a vintage screen-printed gig poster',
            label: 'Vintage gig',
          },
          {
            value: 'a cinematic movie poster with dramatic light',
            label: 'Movie',
          },
          {
            value: 'a playful hand-drawn illustration',
            label: 'Illustrated',
          },
        ],
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['openai/gpt-image-2', 'google/gemini-3-pro-image'],
        settings: {
          prompt:
            'A poster in {style}. The title "{title}" in large clean letters, and "{details}" in small letters at the bottom. If there is a reference photo, build the art around its subject. Strong composition, print-ready.',
          references: ['{photo}'],
          aspectRatio: '2:3',
        },
      },
    ],
    tags: ['poster maker', 'event poster', 'movie poster', 'flyer'],
    slug: 'ai-poster-generator',
    seo: {
      title: 'AI Poster Generator: Posters with Real Text',
      description:
        'Make a poster with your title and details in clean type: Swiss bold, vintage gig, movie or illustrated. Add a photo to build the art around it.',
      steps: howTo('Poster', 'Write the title and details, pick a style and add a photo if you want.'),
      faq: [
        {
          q: 'Is the text spelled right?',
          a: 'Text-strong image models write short titles well. Check every word before you print.',
        },
        {
          q: 'Which size is it?',
          a: 'A 2:3 portrait, the shape of most posters.',
        },
      ],
    },
  },
  {
    id: 'logo-animation',
    name: 'Logo animation',
    summary: 'Your logo builds itself on screen',
    category: 'ads',
    output: 'video',
    inputs: [
      {
        key: 'logo',
        kind: 'image',
        label: 'Logo',
        hint: 'Your logo on a plain background.',
      },
      {
        key: 'style',
        kind: 'choice',
        label: 'Style',
        options: [
          {
            value: 'assembles from glowing particles',
            label: 'Particles',
          },
          {
            value: 'draws itself in one clean line',
            label: 'Line draw',
          },
          {
            value: 'drops in and bounces with a soft shadow',
            label: 'Bounce',
          },
          {
            value: 'melts in from liquid chrome',
            label: 'Liquid chrome',
          },
        ],
      },
    ],
    steps: [
      {
        tool: 'video',
        models: ['bytedance/seedance-2.5', 'bytedance/seedance-2.0-mini', 'kwaivgi/kling-v3.0-pro'],
        needs: ['reference'],
        settings: {
          prompt:
            'A logo reveal on a plain background: the logo from the picture {style}, then holds still and sharp for the last second. Clean, centred, a short whoosh and a soft hit.',
          references: ['{logo}'],
          seconds: 5,
          aspectRatio: '16:9',
          audio: true,
        },
      },
    ],
    tags: ['logo reveal', 'intro', 'brand', 'motion graphics'],
    slug: 'ai-logo-animation',
    seo: {
      title: 'AI Logo Animation: A Logo Reveal from One Image',
      description:
        'Make a logo reveal from your logo image: particles, a line draw, a bounce or liquid chrome. A clean 5-second intro or outro for your videos.',
      steps: howTo('Logo animation', 'Add your logo on a plain background and pick a style.'),
      faq: [
        {
          q: 'Does it keep my logo exact?',
          a: 'The last second holds the logo. Check the take, as small text can change.',
        },
        {
          q: 'Can I use it as an outro?',
          a: 'Yes. Join it at the end of any clip in Create.',
        },
      ],
    },
  },
  {
    id: 'headshot',
    name: 'Headshot',
    summary: 'A studio headshot from any selfie',
    category: 'photo',
    output: 'image',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Selfie',
        hint: 'Your face, front on, in good light.',
      },
      {
        key: 'backdrop',
        kind: 'choice',
        label: 'Backdrop',
        options: [
          {
            value: 'a plain mid-grey studio backdrop',
            label: 'Grey studio',
          },
          {
            value: 'a soft-focus modern office',
            label: 'Office',
          },
          {
            value: 'a warm beige backdrop',
            label: 'Warm beige',
          },
        ],
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['google/gemini-3-pro-image', 'bytedance-seed/seedream-5-0-pro', 'openai/gpt-image-2'],
        needs: ['reference'],
        settings: {
          prompt:
            'A professional headshot of the person in the reference photo: the same face, hair and age, head and shoulders, a dark blazer over a plain top, {backdrop}, soft key light from the left with a gentle fill, 85mm lens at f/2.8, sharp eyes, natural skin texture.',
          references: ['{photo}'],
          aspectRatio: '4:5',
        },
      },
    ],
    trending: true,
    tags: ['linkedin', 'profile photo', 'portrait', 'business'],
    slug: 'ai-headshot-generator',
    seo: {
      title: 'AI Headshot Generator from One Selfie',
      description:
        'Turn one selfie into a studio headshot for LinkedIn, your team page or a CV. Same face, clean light, a backdrop you choose. Try it free.',
      steps: howTo('Headshot', 'Add a selfie, front on, in good light, and pick a backdrop.'),
      faq: [
        {
          q: 'Does it keep my face?',
          a: 'It keeps your face, hair and age from the photo. A clear, front-on selfie gives the closest match.',
        },
        {
          q: 'Can I use it for LinkedIn?',
          a: 'Yes. The result is a 4:5 portrait, ready for a profile photo.',
        },
      ],
    },
  },
  {
    id: 'virtual-try-on',
    name: 'Virtual try-on',
    summary: 'See a garment on a person',
    category: 'photo',
    output: 'image',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Person',
        hint: 'A full-body photo, front on.',
      },
      {
        key: 'garment',
        kind: 'product',
        label: 'Garment',
        hint: 'A photo of the garment, flat or on a hanger.',
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['google/gemini-3-pro-image', 'bytedance-seed/seedream-5-0-pro', 'openai/gpt-image-2'],
        needs: ['reference'],
        settings: {
          prompt:
            'The person from the first reference photo wearing the garment from the second reference photo. Same face, body, pose and background. The garment keeps its exact colour, pattern, fabric and fit details, and drapes naturally. Full body, real photo.',
          references: ['{photo}', '{garment}'],
          aspectRatio: '3:4',
        },
      },
    ],
    trending: true,
    tags: ['try on', 'fashion', 'clothes', 'ecommerce'],
    slug: 'ai-virtual-try-on',
    seo: {
      title: 'AI Virtual Try-On: See Clothes on Any Photo',
      description:
        'See how a garment looks on a person: upload a full-body photo and a photo of the garment. Same face and pose, the garment with its real colour and fit.',
      steps: howTo('Virtual try-on', 'Add a full-body photo and a photo of the garment.'),
      faq: [
        {
          q: 'Does it keep the pattern?',
          a: 'It keeps the colour, pattern and fabric. Busy prints can change a little, so check the take.',
        },
        {
          q: 'Can shops use it?',
          a: 'Yes. Use your own model photos or AI models made in Cast.',
        },
      ],
    },
  },
  {
    id: 'outfit-swap',
    name: 'Outfit swap',
    summary: 'A new outfit from words',
    category: 'photo',
    output: 'image',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'A photo of one person.',
      },
      {
        key: 'outfit',
        kind: 'text',
        label: 'New outfit',
        placeholder: 'a cream linen suit with white sneakers',
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['google/gemini-nano-banana-2.1', 'google/gemini-3-pro-image', 'openai/gpt-image-2'],
        needs: ['reference'],
        settings: {
          prompt:
            'The person from the reference photo wearing {outfit}. Same face, hair, body, pose, light and background. Only the outfit changes.',
          references: ['{photo}'],
          aspectRatio: '3:4',
        },
      },
    ],
    tags: ['outfit change', 'clothes swap', 'style', 'fashion'],
    slug: 'ai-outfit-changer',
    seo: {
      title: 'AI Outfit Changer: Swap Clothes with Words',
      description:
        'Change the outfit in a photo by writing what to wear. The same face, pose, light and background, only the clothes change. One photo, one sentence.',
      steps: howTo('Outfit swap', 'Add a photo of one person and write the new outfit.'),
      faq: [
        {
          q: 'Does the background change?',
          a: 'No. The prompt keeps everything but the outfit.',
        },
        {
          q: 'Can I try many outfits?',
          a: 'Yes. Run it again with a new outfit each time.',
        },
      ],
    },
  },
  {
    id: 'plushie-maker',
    name: 'Plushie',
    summary: 'You or your pet as a plush toy',
    category: 'photo',
    output: 'image',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'A clear photo of a person or a pet.',
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['google/gemini-3-pro-image', 'bytedance-seed/seedream-5-0-pro', 'openai/gpt-image-2'],
        needs: ['reference'],
        settings: {
          prompt:
            'A soft plush toy of the person or pet in the reference photo, sitting on a bed with soft daylight. Stitched seams, felt details, button eyes, the same colours, hair and outfit, cute rounded proportions. A real product photo.',
          references: ['{photo}'],
          aspectRatio: '1:1',
        },
      },
    ],
    tags: ['plush', 'toy', 'cute', 'gift'],
    slug: 'ai-plushie-generator',
    seo: {
      title: 'AI Plushie Generator: Turn a Photo into a Plush Toy',
      description:
        'Turn a photo of yourself, a friend or a pet into a soft plush toy with stitched seams and button eyes. A cute square product photo in one click.',
      steps: howTo('Plushie', 'Add a clear photo of a person or a pet.'),
      faq: [
        {
          q: 'Can I animate the plushie?',
          a: 'Yes. Use the Plushie effect for a clip where you turn into the toy.',
        },
        {
          q: 'Do pets work?',
          a: 'Yes. Pets make some of the cutest plushies.',
        },
      ],
    },
  },
  {
    id: '3d-figure-maker',
    name: '3D figure',
    summary: 'A collectible figure of you, with its box',
    category: 'photo',
    output: 'image',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
        hint: 'A full-body photo of one person.',
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['google/gemini-3-pro-image', 'bytedance-seed/seedream-5-0-pro', 'openai/gpt-image-2'],
        needs: ['reference'],
        settings: {
          prompt:
            'A collectible figure of the person in the reference photo, about 20 cm tall, on a round clear base on a desk. Glossy painted plastic, the same face, hair and outfit. Behind it stands the figure box with a window and the same figure on the art. Soft desk lamp light, a real product photo.',
          references: ['{photo}'],
          aspectRatio: '4:5',
        },
      },
    ],
    trending: true,
    tags: ['action figure', 'figurine', 'collectible', 'toy box'],
    slug: 'ai-action-figure-generator',
    seo: {
      title: 'AI Action Figure Generator: You as a Collectible',
      description:
        'Turn a full-body photo into a glossy collectible figure on a desk with its box behind it. Same face, hair and outfit. A viral figure photo in one click.',
      steps: howTo('3D figure', 'Add a full-body photo of one person.'),
      faq: [
        {
          q: 'Can I add my name to the box?',
          a: 'Open the result in Create and write the name in the prompt.',
        },
        {
          q: 'Is there a video version?',
          a: 'Yes. The 3D figure effect turns your photo into the figure on video.',
        },
      ],
    },
  },
  {
    id: 'angles',
    name: 'Angles',
    summary: 'A new camera angle of your image',
    category: 'photo',
    output: 'image',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Image',
      },
      {
        key: 'angle',
        kind: 'choice',
        label: 'New angle',
        options: [
          {
            value: 'a low angle looking up',
            label: 'Low angle',
          },
          {
            value: 'a high angle looking down',
            label: 'High angle',
          },
          {
            value: 'from behind the subject',
            label: 'From behind',
          },
          {
            value: 'a side profile view',
            label: 'Side profile',
          },
          {
            value: 'straight down from above',
            label: 'Top down',
          },
          {
            value: 'a wide shot that shows the whole place',
            label: 'Wide shot',
          },
        ],
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['google/gemini-3-pro-image', 'bytedance-seed/seedream-5-0-pro', 'openai/gpt-image-2'],
        needs: ['reference'],
        settings: {
          prompt:
            'The same scene as the reference image, seen from {angle}. Same subject, same clothes, same place, same light and time of day. Only the camera position changes.',
          references: ['{photo}'],
          aspectRatio: '16:9',
        },
      },
    ],
    tags: ['camera angle', 'new view', 'coverage', 'storyboard'],
    slug: 'ai-camera-angle-generator',
    seo: {
      title: 'AI Camera Angles: A New View of Any Image',
      description:
        'See any image from a new camera angle: low, high, from behind, side profile, top down or wide. The same subject and light, a new camera position.',
      steps: howTo('Angles', 'Add an image and pick the new angle.'),
      faq: [
        {
          q: 'Why change the angle?',
          a: 'To get more shots of one scene for an edit, a storyboard or an ad.',
        },
        {
          q: 'Does the subject stay the same?',
          a: 'Yes. The prompt keeps the subject, place and light.',
        },
      ],
    },
  },
  {
    id: 'zoom-shots',
    name: 'Zoom shots',
    summary: 'Three framings of one image: wide to close',
    category: 'photo',
    output: 'image',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Image',
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['google/gemini-3-pro-image', 'bytedance-seed/seedream-5-0-pro', 'openai/gpt-image-2'],
        needs: ['reference'],
        settings: {
          prompt:
            'The same scene as the reference image as a wide establishing shot that shows the whole place. Same subject, light and style.',
          references: ['{photo}'],
          aspectRatio: '16:9',
        },
      },
      {
        tool: 'image',
        models: ['google/gemini-3-pro-image', 'bytedance-seed/seedream-5-0-pro', 'openai/gpt-image-2'],
        needs: ['reference'],
        settings: {
          prompt:
            'The same scene as the reference image as a medium close-up of the subject, chest up. Same subject, light and style.',
          references: ['{photo}'],
          aspectRatio: '16:9',
        },
      },
      {
        tool: 'image',
        models: ['google/gemini-3-pro-image', 'bytedance-seed/seedream-5-0-pro', 'openai/gpt-image-2'],
        needs: ['reference'],
        settings: {
          prompt:
            'The same scene as the reference image as an extreme close-up of one telling detail of the subject. Same light and style.',
          references: ['{photo}'],
          aspectRatio: '16:9',
        },
      },
    ],
    tags: ['shot list', 'coverage', 'close up', 'wide shot'],
    slug: 'ai-zoom-shots',
    seo: {
      title: 'Zoom Shots: Wide, Medium and Close from One Image',
      description:
        'Get a wide, a medium close-up and an extreme close-up of one image, with the same subject, light and style. Three shots for an edit in one run.',
      steps: howTo('Zoom shots', 'Add one image.'),
      faq: [
        {
          q: 'Why three framings?',
          a: 'An edit needs wide, medium and close shots to cut between.',
        },
        {
          q: 'Can I animate them?',
          a: 'Yes. Open any result in Create and run it as a video.',
        },
      ],
    },
  },
  {
    id: 'relight',
    name: 'Relight',
    summary: 'New light on a photo',
    category: 'photo',
    output: 'image',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
      },
      {
        key: 'light',
        kind: 'choice',
        label: 'Light',
        options: [
          {
            value: 'golden-hour',
            label: 'Golden hour',
          },
          {
            value: 'softbox',
            label: 'Studio softbox',
          },
          {
            value: 'neon',
            label: 'Neon',
          },
          {
            value: 'overcast',
            label: 'Overcast',
          },
          {
            value: 'candle',
            label: 'Candle',
          },
        ],
      },
    ],
    steps: [
      {
        tool: 'relight',
        models: ['google/gemini-nano-banana-2.1', 'google/gemini-3-pro-image'],
        settings: {
          sourceImageUrl: '{photo}',
          preset: '{light}',
        },
      },
    ],
    tags: ['relighting', 'lighting', 'golden hour', 'studio light'],
    slug: 'ai-relight-photo',
    seo: {
      title: 'AI Relight Photo: Change the Light in a Picture',
      description:
        'Change the light in any photo: golden hour, studio softbox, neon, overcast or candle. Same subject and scene, new light and shadows. One click.',
      steps: howTo('Relight', 'Add a photo and pick the light.'),
      faq: [
        {
          q: 'Does the photo change?',
          a: 'Only the light and shadows. The subject and the scene stay the same.',
        },
        {
          q: 'Can I relight a video?',
          a: 'Pick a Light in the Director when you make the video.',
        },
      ],
    },
  },
  {
    id: 'expand',
    name: 'Expand',
    summary: 'Extend a photo to a new frame',
    category: 'photo',
    output: 'image',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
      },
      {
        key: 'ratio',
        kind: 'choice',
        label: 'New frame',
        options: [
          {
            value: '9:16',
            label: '9:16 vertical',
          },
          {
            value: '16:9',
            label: '16:9 wide',
          },
          {
            value: '1:1',
            label: '1:1 square',
          },
          {
            value: '4:5',
            label: '4:5 portrait',
          },
        ],
      },
    ],
    steps: [
      {
        tool: 'expand',
        models: ['google/gemini-nano-banana-2.1', 'google/gemini-3-pro-image'],
        settings: {
          sourceImageUrl: '{photo}',
          aspectRatio: '{ratio}',
        },
      },
    ],
    tags: ['outpaint', 'uncrop', 'extend image', 'resize'],
    slug: 'ai-image-extender',
    seo: {
      title: 'AI Image Extender: Expand a Photo to Any Frame',
      description:
        'Expand a photo to 9:16, 16:9, 1:1 or 4:5. New edges are painted to match the scene, so a photo fits every format without a crop.',
      steps: howTo('Expand', 'Add a photo and pick the new frame.'),
      faq: [
        {
          q: 'Does it crop my photo?',
          a: 'No. It keeps the whole photo and paints new space around it.',
        },
        {
          q: 'Which frame for Reels and TikTok?',
          a: '9:16 vertical.',
        },
      ],
    },
  },
  {
    id: 'background-remover',
    name: 'Background remover',
    summary: 'The subject on a transparent PNG',
    category: 'photo',
    output: 'image',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
      },
    ],
    steps: [
      {
        tool: 'cutout',
        models: ['google/gemini-nano-banana-2.1', 'google/gemini-3-pro-image'],
        settings: {
          sourceImageUrl: '{photo}',
        },
      },
    ],
    tags: ['remove background', 'transparent', 'png', 'cutout'],
    slug: 'ai-background-remover',
    seo: {
      title: 'AI Background Remover: Transparent PNG in One Click',
      description:
        'Remove the background from any photo and get the subject on a transparent PNG. Clean edges on people, products and pets, ready for any design.',
      steps: howTo('Background remover', 'Add a photo.'),
      faq: [
        {
          q: 'Is the result a transparent PNG?',
          a: 'Yes. The background is removed and the file keeps transparency.',
        },
        {
          q: 'Does it work on hair?',
          a: 'Yes. Fine hair edges come out clean on most photos.',
        },
      ],
    },
  },
  {
    id: 'recolor-product',
    name: 'Recolor product',
    summary: 'Your product in a new colour',
    category: 'photo',
    output: 'image',
    inputs: [
      {
        key: 'product',
        kind: 'product',
        label: 'Product',
        hint: 'A clear photo of the product.',
      },
      {
        key: 'colour',
        kind: 'text',
        label: 'New colour',
        placeholder: 'sage green',
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['google/gemini-nano-banana-2.1', 'google/gemini-3-pro-image', 'openai/gpt-image-2'],
        needs: ['reference'],
        settings: {
          prompt:
            'The product from the reference photo in {colour}. Same shape, material, label, light, shadows and background. Only the colour of the product changes.',
          references: ['{product}'],
          aspectRatio: '1:1',
        },
      },
    ],
    tags: ['color variant', 'colorway', 'product mockup', 'ecommerce'],
    slug: 'ai-product-color-changer',
    seo: {
      title: 'AI Product Color Changer: New Colorways in Seconds',
      description:
        'Show your product in a new colour before you make it. Same shape, label, light and background, only the colour changes. Make every colorway in minutes.',
      steps: howTo('Recolor product', 'Add a product photo and write the new colour.'),
      faq: [
        {
          q: 'Does the label change?',
          a: 'No. The prompt keeps the label and the shape.',
        },
        {
          q: 'Can I make many colours?',
          a: 'Yes. Run it once for each colour.',
        },
      ],
    },
  },
  {
    id: 'room-redesign',
    name: 'Room redesign',
    summary: 'Your room in a new style',
    category: 'photo',
    output: 'image',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Room photo',
      },
      {
        key: 'style',
        kind: 'choice',
        label: 'Style',
        options: [
          {
            value: 'warm Scandinavian: light wood, white walls, linen and plants',
            label: 'Scandinavian',
          },
          {
            value: 'Japanese minimal: low furniture, paper lamps, natural wood',
            label: 'Japanese minimal',
          },
          {
            value: 'mid-century modern: walnut, mustard and teal, brass lamps',
            label: 'Mid-century',
          },
          {
            value: 'cozy cottage: floral fabric, old wood, warm lamps',
            label: 'Cottage',
          },
        ],
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['google/gemini-3-pro-image', 'bytedance-seed/seedream-5-0-pro', 'openai/gpt-image-2'],
        needs: ['reference'],
        settings: {
          prompt:
            'The room from the reference photo redesigned in {style}. Same walls, windows, doors and camera angle. New furniture, textiles, colours and decor. Real interior photo, natural light.',
          references: ['{photo}'],
          aspectRatio: '4:3',
        },
      },
    ],
    tags: ['interior design', 'home', 'redesign', 'decor'],
    slug: 'ai-room-redesign',
    seo: {
      title: 'AI Room Redesign: See Your Room in a New Style',
      description:
        'See your room in a new style: Scandinavian, Japanese minimal, mid-century or cottage. Same walls, windows and angle, new furniture, colour and decor.',
      steps: howTo('Room redesign', 'Add a photo of the room and pick a style.'),
      faq: [
        {
          q: 'Does it keep my room layout?',
          a: 'Yes. The walls, windows, doors and camera angle stay the same.',
        },
        {
          q: 'Can I use it for listings?',
          a: 'Label it as a design idea, not the real room.',
        },
      ],
    },
  },
  {
    id: 'old-photo-restore',
    name: 'Old photo restore',
    summary: 'Restore, colourise and bring an old photo to life',
    category: 'photo',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Old photo',
        hint: 'A scan or a phone photo of the print.',
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['google/gemini-3-pro-image', 'bytedance-seed/seedream-5-0-pro', 'openai/gpt-image-2'],
        needs: ['reference'],
        settings: {
          prompt:
            'The same photo as the reference, restored: scratches, dust and tears removed, faces sharp, natural colour added with true skin tones. Same people, clothes, pose and place.',
          references: ['{photo}'],
          aspectRatio: '4:5',
        },
      },
      {
        tool: 'video',
        from: [1],
        models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
        needs: ['first_frame'],
        settings: {
          prompt:
            'The people in the photo come to life gently: they blink, breathe and smile a little. The camera stays still. Soft room tone.',
          seconds: 5,
          aspectRatio: '4:3',
          audio: false,
        },
      },
    ],
    tags: ['restore photo', 'colorize', 'old photo', 'family'],
    slug: 'ai-old-photo-restoration',
    seo: {
      title: 'AI Photo Restoration: Restore, Colourise and Animate',
      description:
        'Restore an old photo, add natural colour and bring the faces to life with a blink and a smile. From one scan to a restored picture and a short clip.',
      steps: howTo('Old photo restore', 'Add a scan or a photo of the old print.'),
      faq: [
        {
          q: 'Does it change the faces?',
          a: 'It keeps the same people and pose. Check faces that were badly damaged.',
        },
        {
          q: 'Do I get the still too?',
          a: 'Yes. The restored picture is the first result, the clip the second.',
        },
      ],
    },
  },
  {
    id: 'sticker',
    name: 'Sticker',
    summary: 'A die-cut sticker of you or your pet',
    category: 'photo',
    output: 'image',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['google/gemini-3-pro-image', 'bytedance-seed/seedream-5-0-pro', 'openai/gpt-image-2'],
        needs: ['reference'],
        settings: {
          prompt:
            'A cute die-cut sticker of the person or pet in the reference photo: a bold cartoon style, a thick white border around the shape, a soft shadow, on a plain light background.',
          references: ['{photo}'],
          aspectRatio: '1:1',
        },
      },
      {
        tool: 'cutout',
        from: [1],
        models: ['google/gemini-nano-banana-2.1', 'google/gemini-3-pro-image'],
        settings: {},
      },
    ],
    tags: ['sticker maker', 'emoji', 'cartoon', 'png'],
    slug: 'ai-sticker-maker',
    seo: {
      title: 'AI Sticker Maker: Turn a Photo into a Sticker',
      description:
        'Turn a photo of yourself or your pet into a cute die-cut sticker with a white border, then cut it out on a transparent PNG. Ready for chats and print.',
      steps: howTo('Sticker', 'Add a photo of a person or a pet.'),
      faq: [
        {
          q: 'Is the sticker transparent?',
          a: 'Yes. The last step cuts it out on a transparent PNG.',
        },
        {
          q: 'Can I print it?',
          a: 'Yes. Run Upscale on the picture for a large print.',
        },
      ],
    },
  },
  {
    id: 'thumbnail',
    name: 'Thumbnail',
    summary: 'A video thumbnail with a bold title',
    category: 'photo',
    output: 'image',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo of you',
        hint: 'Your face, with a clear expression.',
      },
      {
        key: 'title',
        kind: 'text',
        label: 'Title',
        placeholder: 'I tried every AI video model',
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['openai/gpt-image-2', 'google/gemini-3-pro-image'],
        needs: ['reference'],
        settings: {
          prompt:
            'A video thumbnail, 16:9: the person from the reference photo on the right with a big surprised expression, bold title text "{title}" on the left in huge white letters with a dark outline, a bright clean background, high contrast.',
          references: ['{photo}'],
          aspectRatio: '16:9',
        },
      },
    ],
    tags: ['youtube thumbnail', 'clickbait', 'title', 'cover'],
    slug: 'ai-thumbnail-maker',
    seo: {
      title: 'AI Thumbnail Maker: Bold Video Thumbnails',
      description:
        'Make a video thumbnail with your face and a bold title in huge letters. A bright, high-contrast 16:9 cover from one photo and one line.',
      steps: howTo('Thumbnail', 'Add a photo of your face and write the title.'),
      faq: [
        {
          q: 'How long can the title be?',
          a: 'Three to six words read best on a small screen.',
        },
        {
          q: 'Can I use it on YouTube?',
          a: 'Yes. It is a 16:9 picture, the thumbnail size.',
        },
      ],
    },
  },
  {
    id: 'storyboard',
    name: 'Storyboard',
    summary: '8 consistent frames of one story',
    category: 'fun',
    output: 'image',
    inputs: [
      {
        key: 'photo',
        kind: 'character',
        label: 'Main character',
        hint: 'A picture of the main character, if you have one.',
        optional: true,
      },
      {
        key: 'story',
        kind: 'text',
        label: 'The story',
        placeholder: 'A courier races across a rainy city to deliver a cake on time',
      },
      {
        key: 'style',
        kind: 'choice',
        label: 'Style',
        options: [
          {
            value: 'clean pencil sketches with light grey shading',
            label: 'Pencil',
          },
          {
            value: 'cinematic colour frames',
            label: 'Cinematic',
          },
          {
            value: 'flat colour comic panels',
            label: 'Comic',
          },
        ],
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['openai/gpt-image-2', 'google/gemini-3-pro-image'],
        settings: {
          prompt:
            'A storyboard sheet of 8 numbered panels in a 4 by 2 grid, {style}. The panels tell this story from start to end: {story}. The same main character in every panel; if there is a reference picture, it is that character. Wide, medium and close shots mixed, clear action in each panel, no other text.',
          references: ['{photo}'],
          aspectRatio: '16:9',
        },
      },
    ],
    tags: ['storyboard', 'shot list', 'previs', 'comic'],
    slug: 'ai-storyboard-generator',
    seo: {
      title: 'AI Storyboard Generator: 8 Frames from One Line',
      description:
        'Turn one line of story into an 8-panel storyboard with the same character in every frame: pencil, cinematic or comic. Plan your video before you shoot.',
      steps: howTo('Storyboard', 'Write the story, pick a style and add the main character if you want.'),
      faq: [
        {
          q: 'Is the character the same in every panel?',
          a: 'Yes. All 8 panels are on one sheet, which keeps the character the same.',
        },
        {
          q: 'Can I turn it into a video?',
          a: 'Yes. Start a production and use the storyboard as the shot list.',
        },
      ],
    },
  },
  {
    id: 'bullet-time-scene',
    name: 'Bullet time scene',
    summary: 'You frozen mid-air while the camera circles',
    category: 'video',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo of you',
        hint: 'A full-body photo.',
      },
      {
        key: 'action',
        kind: 'text',
        label: 'The moment',
        optional: true,
        placeholder: 'jumps over a puddle and kicks up water',
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['google/gemini-3-pro-image', 'bytedance-seed/seedream-5-0-pro', 'openai/gpt-image-2'],
        needs: ['reference'],
        settings: {
          prompt:
            'The person from the reference photo frozen in mid-air as they {action}, water drops and dust hanging still around them, a city street, dramatic light.',
          references: ['{photo}'],
          aspectRatio: '16:9',
        },
      },
      {
        tool: 'video',
        from: [1],
        models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'bytedance/seedance-2.0-mini'],
        needs: ['first_frame'],
        director: {
          moves: ['bullet-time'],
          ramp: 'bullet-time',
        },
        settings: {
          prompt: 'The person hangs frozen in mid-air with drops around them, then lands as time returns.',
          seconds: 6,
          aspectRatio: '16:9',
          audio: true,
        },
      },
    ],
    trending: true,
    tags: ['bullet time', 'matrix', 'freeze frame', 'slow motion'],
    slug: 'bullet-time-scene',
    preview: {
      preview: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-bullet-time-scene-360.mp4',
      poster: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-bullet-time-scene.jpg',
      video: 'https://cdn.looptake.com/media/showcase/v3/presets/preset-bullet-time-scene.mp4',
      model: 'bytedance/seedance-2.5',
    },
    seo: {
      title: 'Bullet Time Scene: Freeze Yourself Mid-Air with AI',
      description:
        'Freeze yourself in mid-air with drops hanging around you while the camera circles, then land as time returns. A bullet time scene from one photo.',
      steps: howTo('Bullet time scene', 'Add a full-body photo and write the moment.'),
      faq: [
        {
          q: 'Do I need a camera rig?',
          a: 'No. One full-body photo is enough.',
        },
        {
          q: 'How long is the clip?',
          a: 'Six seconds: the freeze, the sweep and the landing.',
        },
      ],
    },
  },
  {
    id: 'upscale',
    name: 'Upscale',
    summary: 'A sharper, larger video',
    category: 'video',
    output: 'video',
    inputs: [
      {
        key: 'clip',
        kind: 'video',
        label: 'Your clip',
        hint: 'A clip up to 30 seconds.',
      },
      {
        key: 'mode',
        kind: 'choice',
        label: 'Mode',
        options: [
          {
            value: 'precise',
            label: 'Precise: keep every detail',
          },
          {
            value: 'creative',
            label: 'Creative: add fine detail',
          },
        ],
      },
    ],
    steps: [
      {
        tool: 'upscale',
        models: ['black-forest-labs/flux-video-upscale'],
        settings: {
          prompt: 'Upscale the clip. Keep every detail, colour and motion as it is.',
          sourceVideoUrl: '{clip}',
          tier: '{mode}',
        },
      },
    ],
    tags: ['4k', 'enhance', 'sharpen', 'resolution'],
    slug: 'ai-video-upscaler',
    seo: {
      title: 'AI Video Upscaler: Sharper, Larger Video',
      description:
        'Upscale a video to a sharper, larger size. Precise keeps every detail as it is; Creative adds fine detail. Finish a draft at up to three times the size.',
      steps: howTo('Upscale', 'Add your clip and pick a mode.'),
      faq: [
        {
          q: 'How large can it go?',
          a: 'Up to three times the size of the clip, about 4K from a 1080p clip.',
        },
        {
          q: 'Should I pick Precise or Creative?',
          a: 'Precise for real footage, Creative for AI clips that need more detail.',
        },
      ],
    },
  },
  {
    id: 'face-swap',
    name: 'Face swap',
    summary: 'A new face on the person in a clip',
    category: 'video',
    output: 'video',
    inputs: [
      {
        key: 'clip',
        kind: 'video',
        label: 'Your clip',
        hint: 'A clip with one person in frame.',
      },
      {
        key: 'face',
        kind: 'character',
        label: 'Face',
        hint: 'One face, front on, eyes open, even light.',
      },
    ],
    steps: [
      {
        tool: 'faceswap',
        models: ['alibaba/wan-3.0'],
        settings: {
          sourceVideoUrl: '{clip}',
          references: ['{face}'],
          consent: true,
        },
      },
    ],
    tags: ['face swap', 'deepfake', 'face replace', 'video'],
    slug: 'ai-face-swap-video',
    seo: {
      title: 'AI Face Swap for Video, with Consent',
      description:
        'Put the face from a picture on the person in your clip. You confirm you have the right to use the face. The motion and sound of the clip stay the same.',
      steps: howTo('Face swap', 'Add your clip, a front-on picture of the face, and confirm you have the right to use it.'),
      faq: [
        {
          q: 'Why do I have to confirm consent?',
          a: 'A face belongs to a person. The run keeps your confirmation and its time.',
        },
        {
          q: 'Is the sound kept?',
          a: 'Yes. The clip keeps its sound.',
        },
      ],
    },
  },
  {
    id: 'sketch-to-video',
    name: 'Sketch to video',
    summary: 'A sketch becomes a real moving scene',
    category: 'video',
    output: 'video',
    inputs: [
      {
        key: 'sketch',
        kind: 'image',
        label: 'Sketch',
        hint: 'A drawing on paper or a tablet.',
      },
      {
        key: 'scene',
        kind: 'text',
        label: 'What it shows',
        optional: true,
        placeholder: 'a lighthouse on a cliff at night in a storm',
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['google/gemini-3-pro-image', 'bytedance-seed/seedream-5-0-pro', 'openai/gpt-image-2'],
        needs: ['reference'],
        settings: {
          prompt:
            'A real photo of the scene in the reference sketch: {scene}. Keep the layout, shapes and camera angle of the sketch exactly.',
          references: ['{sketch}'],
          aspectRatio: '16:9',
        },
      },
      {
        tool: 'video',
        from: [1],
        models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'bytedance/seedance-2.0-mini'],
        needs: ['first_frame'],
        settings: {
          prompt: 'The scene comes to life: {scene}, with natural motion of wind, water and light.',
          seconds: 5,
          aspectRatio: '16:9',
          audio: true,
        },
      },
    ],
    tags: ['sketch to image', 'drawing to video', 'concept art', 'previs'],
    slug: 'sketch-to-video',
    seo: {
      title: 'Sketch to Video: Turn a Drawing into a Real Scene',
      description:
        'Turn a sketch into a real scene with the same layout and angle, then into a moving clip with wind, water and light. From paper to video in one run.',
      steps: howTo('Sketch to video', 'Add a sketch and write what it shows.'),
      faq: [
        {
          q: 'Does it keep my layout?',
          a: 'Yes. The first step keeps the shapes and angle of the sketch.',
        },
        {
          q: 'Do I get the still image too?',
          a: 'Yes. The real scene is the first result.',
        },
      ],
    },
  },
  {
    id: 'draw-to-edit',
    name: 'Draw to edit',
    summary: 'Draw arrows on a frame, get that motion',
    category: 'video',
    output: 'video',
    inputs: [
      {
        key: 'frame',
        kind: 'image',
        label: 'Frame',
        hint: 'The clean frame to start from.',
      },
      {
        key: 'marks',
        kind: 'image',
        label: 'Frame with marks',
        hint: 'The same frame with arrows and marks drawn on it.',
      },
      {
        key: 'note',
        kind: 'text',
        label: 'What the marks mean',
        optional: true,
        placeholder: 'the car drives along the arrow and the bird flies up',
      },
    ],
    steps: [
      {
        tool: 'video',
        models: ['bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-pro', 'bytedance/seedance-2.0-mini'],
        needs: ['first_frame', 'reference'],
        settings: {
          prompt:
            'Start from the first frame. The second reference picture is the same frame with arrows and marks drawn on it: use them only as directions for the motion and never draw them in the video. {note}. Everything else stays as it is.',
          firstFrame: '{frame}',
          references: ['{marks}'],
          seconds: 5,
          aspectRatio: '16:9',
          audio: true,
        },
      },
    ],
    tags: ['draw to video', 'motion path', 'arrows', 'direct motion'],
    slug: 'draw-to-video',
    seo: {
      title: 'Draw to Video: Direct the Motion with Arrows',
      description:
        'Draw arrows and marks on a frame to show what moves where, and get a clip that follows them. The marks guide the motion and never show in the video.',
      steps: howTo('Draw to edit', 'Add the clean frame, the same frame with your marks and a short note.'),
      faq: [
        {
          q: 'Do the arrows show in the video?',
          a: 'No. The prompt uses them only as directions.',
        },
        {
          q: 'Which model follows the marks best?',
          a: 'Run two video models side by side and keep the take that follows the path.',
        },
      ],
    },
  },
  {
    id: 'before-after',
    name: 'Before and after',
    summary: 'A photo transforms into its after',
    category: 'video',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Before',
      },
      {
        key: 'after',
        kind: 'text',
        label: 'The after',
        placeholder: 'the empty room is now a bright furnished living room',
      },
    ],
    steps: [
      {
        tool: 'video',
        models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
        needs: ['first_frame'],
        settings: {
          prompt:
            'The camera holds still on the photo. At 1 s a soft wipe of light crosses the frame from left to right and changes it: {after}. The final frame holds on the after. Gentle whoosh.',
          firstFrame: '{photo}',
          seconds: 5,
          aspectRatio: '9:16',
          audio: true,
        },
      },
    ],
    tags: ['before after', 'transformation', 'makeover', 'renovation'],
    slug: 'before-after-video',
    seo: {
      title: 'Before and After Video: A Makeover Reveal with AI',
      description:
        'Make a before and after reveal from one photo: a wipe of light turns the before into the after you write. For makeovers, renovations and glow ups.',
      steps: howTo('Before and after', 'Add the before photo and write the after.'),
      faq: [
        {
          q: 'What can change?',
          a: 'Rooms, gardens, cars, outfits and hair all work well.',
        },
        {
          q: 'Is it a real result?',
          a: 'No. It shows an idea of the after, made with AI.',
        },
      ],
    },
  },
  {
    id: 'caption-clip',
    name: 'Caption clip',
    summary: 'Word-timed captions on your clip',
    category: 'video',
    output: 'video',
    inputs: [
      {
        key: 'clip',
        kind: 'video',
        label: 'Your clip',
        hint: 'A clip with speech.',
      },
    ],
    steps: [
      {
        tool: 'caption',
        settings: {
          sourceVideoUrl: '{clip}',
        },
      },
    ],
    tags: ['subtitles', 'captions', 'auto captions', 'accessibility'],
    slug: 'auto-caption-video',
    seo: {
      title: 'Auto Caption Video: Word-Timed Captions on Any Clip',
      description:
        'Add word-timed captions to any clip with speech. Looptake listens, times each word and burns the captions in. Ready for Reels, TikTok and Shorts.',
      steps: howTo('Caption clip', 'Add your clip.'),
      faq: [
        {
          q: 'Which languages work?',
          a: 'The transcriber hears most major languages.',
        },
        {
          q: 'Can I change the caption style?',
          a: 'Yes. Open the clip in Create to pick a style, a position and colours.',
        },
      ],
    },
  },
  {
    id: 'vertical-reframe',
    name: 'Vertical reframe',
    summary: 'Any clip in 9:16 for Shorts',
    category: 'video',
    output: 'video',
    inputs: [
      {
        key: 'clip',
        kind: 'video',
        label: 'Your clip',
        hint: 'An MP4, MOV or WebM up to 30 seconds.',
      },
    ],
    steps: [
      {
        tool: 'reframe',
        settings: {
          sourceVideoUrl: '{clip}',
          aspectRatio: '9:16',
          fit: 'crop',
        },
      },
    ],
    tags: ['9:16', 'vertical video', 'resize', 'shorts'],
    slug: 'convert-video-to-vertical',
    seo: {
      title: 'Convert Video to Vertical: Any Clip in 9:16',
      description:
        'Turn a wide video into a 9:16 vertical clip for Reels, TikTok and Shorts. The frame is cropped to fill the screen. Free, and no model runs.',
      steps: howTo('Vertical reframe', 'Add your clip.'),
      faq: [
        {
          q: 'Does it cost anything?',
          a: 'No. It runs on our servers without a model.',
        },
        {
          q: 'What happens to the sides of a wide clip?',
          a: 'The frame is cropped to the middle. Keep the subject near the centre of the clip.',
        },
      ],
    },
  },
  {
    id: 'talking-photo',
    name: 'Talking photo',
    summary: 'A portrait that speaks your words',
    category: 'voice',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Portrait',
        hint: 'One face, front on, mouth closed.',
      },
      {
        key: 'script',
        kind: 'text',
        label: 'What they say',
        placeholder: 'Hi! This is a photo, and now it talks.',
      },
    ],
    steps: [
      {
        tool: 'lipsync',
        models: ['heygen/avatar-iv'],
        settings: {
          firstFrame: '{photo}',
          script: '{script}',
        },
      },
    ],
    trending: true,
    tags: ['talking avatar', 'photo to video', 'lip sync', 'avatar'],
    slug: 'ai-talking-photo',
    seo: {
      title: 'AI Talking Photo: Make a Photo Speak',
      description:
        'Make any portrait speak your words with natural lip, jaw and head movement. Add a photo, write the script and get a talking clip in one run.',
      steps: howTo('Talking photo', 'Add a front-on portrait and write what they say.'),
      faq: [
        {
          q: 'How long can the script be?',
          a: 'Up to about two minutes of speech.',
        },
        {
          q: 'Can I use my own voice?',
          a: 'Use Lip-sync with a recording of your voice.',
        },
      ],
    },
  },
  {
    id: 'lip-sync',
    name: 'Lip-sync',
    summary: 'Your clip says new words',
    category: 'voice',
    output: 'video',
    inputs: [
      {
        key: 'clip',
        kind: 'video',
        label: 'Your clip',
        hint: 'A clip with one face, front on.',
      },
      {
        key: 'script',
        kind: 'text',
        label: 'New words',
        placeholder: 'Thanks for watching. See you tomorrow.',
      },
    ],
    steps: [
      {
        tool: 'resync',
        models: ['heygen/avatar-iv'],
        settings: {
          sourceVideoUrl: '{clip}',
          script: '{script}',
        },
      },
    ],
    tags: ['lip sync', 'redub', 'change words', 'talking'],
    slug: 'ai-lip-sync-video',
    seo: {
      title: 'AI Lip Sync: Make a Clip Say New Words',
      description:
        'Make the person in your clip say new words. Write the script and the face, jaw and head move with the new speech. For fixes, ads and translations.',
      steps: howTo('Lip-sync', 'Add your clip and write the new words.'),
      faq: [
        {
          q: 'Does it keep the clip?',
          a: 'It animates one frame of your clip to the new speech, so keep the person front on.',
        },
        {
          q: 'Can I use my own recording?',
          a: 'Yes. Open it in Create and add a recording in place of the script.',
        },
      ],
    },
  },
  {
    id: 'dub',
    name: 'Dub',
    summary: 'Your clip in another language',
    category: 'voice',
    output: 'video',
    inputs: [
      {
        key: 'clip',
        kind: 'video',
        label: 'Your clip',
        hint: 'A clip with speech.',
      },
      {
        key: 'language',
        kind: 'choice',
        label: 'Language',
        options: [
          {
            value: 'es-419',
            label: 'Spanish',
          },
          {
            value: 'fr-FR',
            label: 'French',
          },
          {
            value: 'de',
            label: 'German',
          },
          {
            value: 'pt-BR',
            label: 'Portuguese',
          },
          {
            value: 'ja',
            label: 'Japanese',
          },
          {
            value: 'hi',
            label: 'Hindi',
          },
        ],
      },
    ],
    steps: [
      {
        tool: 'dub',
        models: ['elevenlabs/eleven-v4'],
        settings: {
          sourceVideoUrl: '{clip}',
          languages: ['{language}'],
        },
      },
    ],
    tags: ['dubbing', 'translate video', 'voice over', 'language'],
    slug: 'ai-video-dubbing',
    seo: {
      title: 'AI Video Dubbing: Your Clip in Another Language',
      description:
        'Dub your clip into Spanish, French, German, Portuguese, Japanese or Hindi. Looptake transcribes, translates and speaks it in a natural voice.',
      steps: howTo('Dub', 'Add a clip with speech and pick a language.'),
      faq: [
        {
          q: 'Is the voice natural?',
          a: 'Yes. A natural voice speaks the translation.',
        },
        {
          q: 'Can it match my lips?',
          a: 'Open it in Create and turn on lip re-sync for one-speaker clips.',
        },
      ],
    },
  },
  {
    id: 'musical-card',
    name: 'Musical card',
    summary: 'A song and a cartoon clip for someone you love',
    category: 'voice',
    output: 'video',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo of them',
        hint: 'A clear photo of one face.',
      },
      {
        key: 'name',
        kind: 'text',
        label: 'Their name',
        placeholder: 'Maya',
      },
      {
        key: 'facts',
        kind: 'text',
        label: 'Three things about them',
        placeholder: 'loves hiking, bakes the best bread, never misses a sunrise',
      },
      {
        key: 'occasion',
        kind: 'choice',
        label: 'Occasion',
        options: [
          {
            value: 'birthday',
            label: 'Birthday',
          },
          {
            value: 'anniversary',
            label: 'Anniversary',
          },
          {
            value: 'thank you',
            label: 'Thank you',
          },
          {
            value: 'graduation',
            label: 'Graduation',
          },
        ],
      },
      {
        key: 'genre',
        kind: 'choice',
        label: 'Genre',
        options: [
          {
            value: 'upbeat pop',
            label: 'Pop',
          },
          {
            value: 'acoustic folk',
            label: 'Folk',
          },
          {
            value: 'funky disco',
            label: 'Disco',
          },
          {
            value: 'gentle lullaby',
            label: 'Lullaby',
          },
        ],
      },
    ],
    steps: [
      {
        tool: 'music',
        models: ['google/lyria-3-pro-preview'],
        settings: {
          prompt:
            "A short {genre} song with vocals for {name}'s {occasion}. The lyrics name {name} and sing about this: {facts}. A catchy chorus that repeats the name. Warm and happy.",
        },
      },
      {
        tool: 'image',
        models: ['google/gemini-3-pro-image', 'bytedance-seed/seedream-5-0-pro', 'openai/gpt-image-2'],
        needs: ['reference'],
        settings: {
          prompt:
            'A cheerful cartoon of the person in the reference photo, same face and hair, celebrating a {occasion} with confetti and balloons, bright colours, clean outlines.',
          references: ['{photo}'],
          aspectRatio: '9:16',
        },
      },
      {
        tool: 'video',
        from: [2],
        models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
        needs: ['first_frame'],
        settings: {
          prompt: 'The cartoon person dances happily as confetti falls, bouncy cartoon motion.',
          seconds: 5,
          aspectRatio: '9:16',
          audio: false,
        },
      },
      {
        tool: 'video',
        from: [2],
        models: ['bytedance/seedance-2.0-mini', 'bytedance/seedance-2.5', 'kwaivgi/kling-v3.0-std'],
        needs: ['first_frame'],
        settings: {
          prompt: 'The cartoon person blows a kiss to the camera and waves as balloons float up, bouncy cartoon motion.',
          seconds: 5,
          aspectRatio: '9:16',
          audio: false,
        },
      },
      {
        tool: 'join',
        from: [3, 4, 1],
        settings: {},
      },
    ],
    trending: true,
    tags: ['birthday song', 'personal song', 'greeting card', 'gift'],
    slug: 'ai-musical-card',
    seo: {
      title: 'AI Musical Card: A Personal Song and Cartoon',
      description:
        'Make a musical card: an original song with their name and your facts, and a cartoon of them that dances to it. For birthdays, anniversaries and thanks.',
      steps: howTo('Musical card', 'Add a photo, their name and three facts, then pick the occasion and the genre.'),
      faq: [
        {
          q: 'Is the song original?',
          a: 'Yes. The music model writes a new song with vocals from your facts.',
        },
        {
          q: 'How long is the card?',
          a: 'The two cartoon clips run under the song, about 10 seconds.',
        },
      ],
    },
  },
  {
    id: 'meme-maker',
    name: 'Meme maker',
    summary: 'A meme from your photo and two lines',
    category: 'fun',
    output: 'image',
    inputs: [
      {
        key: 'photo',
        kind: 'image',
        label: 'Photo',
      },
      {
        key: 'top',
        kind: 'text',
        label: 'Top line',
        placeholder: 'ME AT 9 AM',
      },
      {
        key: 'bottom',
        kind: 'text',
        label: 'Bottom line',
        optional: true,
        placeholder: 'ME AT 9:05 AM',
      },
    ],
    steps: [
      {
        tool: 'image',
        models: ['openai/gpt-image-2', 'google/gemini-3-pro-image'],
        needs: ['reference'],
        settings: {
          prompt:
            'A classic meme image: the photo from the reference, with "{top}" at the top and "{bottom}" at the bottom in big white bold letters with a black outline. Keep the photo as it is.',
          references: ['{photo}'],
          aspectRatio: '1:1',
        },
      },
    ],
    tags: ['meme generator', 'funny', 'caption', 'reaction'],
    slug: 'ai-meme-generator',
    seo: {
      title: 'AI Meme Generator: Your Photo, Two Lines, Done',
      description:
        'Make a meme from your photo and two lines of text in big white bold letters. Square and ready to share in chats, posts and stories.',
      steps: howTo('Meme maker', 'Add a photo and write the top and bottom lines.'),
      faq: [
        {
          q: 'Is the text spelled right?',
          a: 'Text-strong image models write short lines well. Check every word before you post.',
        },
        {
          q: 'Can I make a video meme?',
          a: 'Yes. Open any effect in Create and add a line in quotes.',
        },
      ],
    },
  },
];
