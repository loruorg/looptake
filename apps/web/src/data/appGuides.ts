/**
 * The guides on the app pages that people search for most: how to get a good result, by the app's
 * address. The inputs, the steps and the short answers of each app are in `apps.ts`.
 */
import type { FamilyPage, FamilySection } from './family';

export interface PresetGuide {
  readonly sections: readonly FamilySection[];
  readonly faq: FamilyPage['faq'];
}

export const APP_GUIDES: Readonly<Record<string, PresetGuide>> = {
  'ai-headshot-generator': {
    sections: [
      {
        title: 'Take a better selfie first',
        body: ['The app can change the light, the clothes and the wall behind you. It cannot invent the side of your face that the photo does not show.'],
        points: [
          { title: 'Face a window', body: 'Soft light from the front shows skin and eyes. A lamp above you makes dark eye sockets.' },
          { title: 'Hold the phone at eye level', body: 'And at arm’s length or farther. A phone close to the face makes the nose bigger.' },
          { title: 'Take off what is not you', body: 'Sunglasses, a hat or a mask will come back in the result, or leave a blur.' },
          { title: 'Relax the mouth', body: 'A small smile survives the change better than a wide laugh.' },
        ],
      },
      {
        title: 'When to use a photographer',
        body: ['A generated headshot is fine for a profile picture or a speaker page. For a passport, an ID or a press photo, use a real one. Passport offices refuse pictures that were changed with AI.'],
      },
    ],
    faq: [{ q: 'How many selfies do I need?', a: 'One. Run it a few times and keep the one that your friends would recognise.' }],
  },
  'ai-background-remover': {
    sections: [
      {
        title: 'What makes a clean cutout',
        body: ['The edge is only as clear as the photo. A sharp subject on a wall of another color cuts well. Motion blur, glass and smoke do not have a real edge, so check those at full size.'],
        points: [
          { title: 'For a shop', body: 'Put the cutout on white and keep the shadow soft. The [product photo app](/apps/ai-product-photo) does both.' },
          { title: 'For a video', body: 'Use the PNG as the first frame, or place it in a new scene with [product placement](/apps/ai-product-placement).' },
          { title: 'For a thumbnail', body: 'A person cut out in front of large text reads well on a phone.' },
        ],
      },
    ],
    faq: [{ q: 'Can I remove the background of a video?', a: 'No. It takes a photo and gives a PNG.' }],
  },
  'ai-lip-sync-video': {
    sections: [
      {
        title: 'Lines that look right on a mouth',
        body: ['Viewers forgive a soft picture before they forgive a mouth that is late. Most of that is decided in the script.'],
        points: [
          { title: 'Short sentences', body: 'Leave a breath after each one. A person who never stops looks like a machine.' },
          { title: 'Watch B, M and P', body: 'The lips must close on these. Play the result without sound and look for them.' },
          { title: 'Write numbers as words', body: '"Twenty-four" is read as you expect. "24/7" may not be.' },
          { title: 'Keep the hands down', body: 'A hand in front of the mouth hides the sync and often melts.' },
        ],
      },
    ],
    faq: [
      { q: 'What is the difference between lip-sync and dubbing?', a: 'Lip-sync gives a person new words that you write. [Dubbing](/apps/ai-video-dubbing) translates the words that are already there.' },
      { q: 'Can I lip-sync a photo?', a: 'Yes, with the [talking photo app](/apps/ai-talking-photo).' },
    ],
  },
  'ai-face-swap-video': {
    sections: [
      {
        title: 'Pick a clip that swaps well',
        body: ['One person, in focus, with the whole face visible most of the time. Hair over the eyes, a hand on the chin or a turn to the side are the places where a swap breaks.'],
        points: [
          { title: 'Match the light', body: 'A face in flat light looks pasted on a person in hard sun. Take the face photo in the same kind of light.' },
          { title: 'Match the head', body: 'The shape of the head and the hair stay from the clip. A similar build looks more real.' },
          { title: 'Check the turns', body: 'Step through the frames where the head moves fastest.' },
        ],
      },
      {
        title: 'Permission comes first',
        body: ['Use your own face, or the face of someone who agreed to this video. Never use a public figure, a stock photo or a person who does not know. Label the video as AI when you post it. The [face swap guide](/blog/face-swap-a-video) has the details.'],
      },
    ],
    faq: [{ q: 'Is face swap legal?', a: 'With permission, in most places. Without it, it can break privacy, image and fraud laws, and the rules of each platform.' }],
  },
  'ai-storyboard-generator': {
    sections: [
      {
        title: 'Write the story in beats',
        body: ['Eight frames need eight moments. If you write one sentence, the app spreads it thin. Give it a start, a turn and an end.'],
        points: [
          { title: 'Weak', body: '"A courier delivers a parcel in the rain."' },
          { title: 'Better', body: '"A courier runs through rain with a parcel. The street floods. He climbs a fire escape. The address is a boat. The boat leaves. He throws the parcel. A hand catches it. It is an umbrella."' },
        ],
      },
      {
        title: 'Read the board before you shoot',
        body: [
          'Cover the text and look at the pictures only. You should still follow the story. Then check that people stay on the same side of the frame, and that two frames in a row are not the same size.',
          'To plan by hand, or to add lines and seconds, use the free [storyboard template](/templates/storyboard) and the [shot list template](/templates/shot-list).',
        ],
      },
    ],
    faq: [
      { q: 'Can it make a storyboard from a script?', a: 'This app takes a short story. For a full script, start a [production](/productions): the Director agent splits it into scenes and draws a still for each shot.' },
      { q: 'Which style should I pick?', a: 'Pencil to plan, because nobody argues about colors. Cinematic to show a client. Comic when the frames are the final result.' },
    ],
  },
  'ai-video-upscaler': {
    sections: [
      {
        title: 'Upscale last, and only the keeper',
        body: [
          'Upscaling costs by the size and the length of the clip. Edit first, then upscale the seconds that stay in the cut.',
          'For AI clips, a cheap draft and one upscale often cost less than a run at full resolution. See [draft, then finish](/blog/draft-then-finish-ai-video).',
        ],
      },
      {
        title: 'What it cannot fix',
        body: ['A larger picture shows mistakes more clearly. Fix a wrong hand, a changed face or garbled text before you upscale. Footage that is out of focus gets sharper edges, but the detail in them is a guess.'],
      },
    ],
    faq: [{ q: 'Do I need 4K for TikTok or Reels?', a: 'No. Phones show these feeds at 1080 by 1920. Upscale for a TV, a cinema or a crop.' }],
  },
  'ai-talking-photo': {
    sections: [
      {
        title: 'Choose the portrait',
        body: ['One face, turned to the camera, with the mouth closed. Teeth in the photo confuse the first words. Leave some room above the head, because people nod when they speak.'],
      },
      {
        title: 'What people make with it',
        body: [],
        points: [
          { title: 'A presenter', body: 'One portrait that reads a new script each week. See [AI avatars](/ai-influencers).' },
          { title: 'A character with a voice', body: 'A drawing or a mascot that answers questions.' },
          { title: 'A family photo', body: 'Restore it first with [old photo restore](/apps/ai-old-photo-restoration), and ask the family.' },
          { title: 'A pet', body: 'It works best when the snout points at the camera. See [talking animal videos](/blog/talking-animal-videos-with-ai).' },
        ],
      },
    ],
    faq: [{ q: 'Can I make a photo of a real person talk?', a: 'Only with their permission, or if it is you. Do not put words in the mouth of a public figure. Label the clip as AI.' }],
  },
  'ai-avatar-generator': {
    sections: [
      {
        title: 'Make it readable at 40 pixels',
        body: ['A profile picture is mostly seen as a small circle. Fill the frame with the face, keep the background one color, and use a style with clear outlines. Pixel art and flat vector stay readable. Fine lines do not.'],
      },
      {
        title: 'Use the same one everywhere',
        body: ['People find you by the picture before they read the name. If you also make videos, save the avatar as an Element and it can appear in them. See [consistent characters](/use-cases/consistent-characters).'],
      },
    ],
    faq: [{ q: 'Can I make a talking avatar?', a: 'Yes. Put the picture in the [talking photo app](/apps/ai-talking-photo), or make a presenter with [AI avatars](/ai-influencers).' }],
  },
  'ai-action-figure-generator': {
    sections: [
      {
        title: 'A photo that makes a good figure',
        body: ['The app copies what you wear and hold, so dress for it. A plain T-shirt makes a plain figure.'],
        points: [
          { title: 'Show the whole body', body: 'With the shoes. The part that is outside the photo is invented.' },
          { title: 'Hold one thing', body: 'A guitar, a pan or a skateboard tells people who the figure is.' },
          { title: 'Strike a pose', body: 'Arms away from the body give a clear shape inside the box.' },
        ],
      },
      {
        title: 'Then make it move',
        body: ['The [3D figure effect](/effects/3d-figure-effect) turns the same photo into a short video. For a soft version, try the [plushie](/apps/ai-plushie-generator).'],
      },
    ],
    faq: [{ q: 'Can I order the figure as a real toy?', a: 'Not from Looptake. The result is a picture. A 3D printing service needs a 3D model, which this app does not make.' }],
  },
  'ai-old-photo-restoration': {
    sections: [
      {
        title: 'Scan it well',
        body: ['A flat scan at 600 dpi keeps detail that a phone photo loses. With a phone, stand next to a window, turn off the flash and hold it parallel to the print.'],
      },
      {
        title: 'What is real and what is a guess',
        body: [
          'Scratches and stains are easy to remove, because the picture around them is known. A torn face is not. The app fills it with a likely face, and that may be a stranger’s. Compare the result with other photos of the same person.',
          'Colors are guesses too. If somebody remembers a green coat, open the result in Create and ask for it. Keep the scan, and write "restored with AI" on the copy, so that nobody mistakes it for the original later.',
        ],
      },
    ],
    faq: [{ q: 'Can I get only the still picture?', a: 'The app makes both. The still is the first result, so download it and leave the clip.' }],
  },
  'ai-video-dubbing': {
    sections: [
      {
        title: 'Before you dub',
        body: ['Spanish and German need more words than English for the same idea. If your script is dense, the translation has to rush. Leave pauses, or cut a sentence.'],
        points: [
          { title: 'Test one language', body: 'Post it for two weeks and look at the watch time before you make six.' },
          { title: 'Ask a speaker', body: 'Names, jokes and prices are what a translation gets wrong.' },
          { title: 'Change the text on screen', body: 'Captions and signs in the old language give it away. Add new ones with [auto captions](/apps/auto-caption-video).' },
        ],
      },
    ],
    faq: [
      { q: 'Does it keep the voice of the speaker?', a: 'This app uses a natural stock voice. To keep the speaker’s own voice, see [AI dubbing that keeps the voice](/blog/dub-a-video-and-keep-the-voice).' },
      { q: 'Can I dub into a language that is not in the list?', a: 'Open the clip in Create. It has more languages than the app.' },
    ],
  },
  'ai-character-sheet-generator': {
    sections: [
      {
        title: 'What to put in the description',
        body: ['Write what stays the same in every scene, and leave out what changes.'],
        points: [
          { title: 'Keep', body: 'Age, build, hair, one or two pieces of clothing with colors, one odd detail.' },
          { title: 'Leave out', body: 'Mood, action, place and light. They belong in the prompt of each shot.' },
          { title: 'One odd detail', body: 'A chipped tooth, a yellow scarf, goggles. It makes the character easy to recognise, also in a wide shot.' },
        ],
      },
      {
        title: 'Use the sheet',
        body: ['Save it as an Element and write @ and the name in your prompts. Models then get the same views each time. The [guide to character, set and prop sheets](/blog/character-set-prop-sheets) shows the whole method, and the [series bible template](/templates/series-bible) keeps the facts.'],
      },
    ],
    faq: [
      { q: 'What is a character turnaround?', a: 'The same character drawn from the front, the side and the back. Animators have used turnarounds for decades to keep a character on model. AI models need them for the same reason.' },
    ],
  },
  'ai-motion-transfer': {
    sections: [
      {
        title: 'Match the first pose',
        body: ['The character starts from its picture and then follows the clip. If the dancer starts with arms down and your character has them up, the first half second jumps. Trim the clip, or make a picture in the same pose.'],
      },
      {
        title: 'Moves that work and moves that do not',
        body: [],
        points: [
          { title: 'Good', body: 'Walks, waves, slow dances, one person who stays in the frame.' },
          { title: 'Hard', body: 'Floor work, spins, crossed legs, and hands that touch the face.' },
          { title: 'Very hard', body: 'Two people who hold each other. Cut the clip so that only one is visible.' },
        ],
      },
    ],
    faq: [{ q: 'Can I use a dance from TikTok?', a: 'The moves and the clip belong to the people who made them. Film your own version, or ask. See [AI motion transfer](/blog/ai-motion-transfer).' }],
  },
  'auto-caption-video': {
    sections: [
      {
        title: 'Check three things',
        body: ['The timing is automatic. The meaning is your job.'],
        points: [
          { title: 'Names and brands', body: 'The transcriber writes what it hears. Your product name is the most likely mistake.' },
          { title: 'Numbers', body: '"Fifteen" and "fifty" sound alike.' },
          { title: 'Place', body: 'Keep the text above the lowest quarter of a vertical video, where the apps put the caption and the buttons. The [safe zone checker](/safe-zone-checker) shows it.' },
        ],
      },
    ],
    faq: [
      { q: 'Should I burn in the captions or use the platform’s own?', a: 'Burned-in captions look the same everywhere and you choose the style. The platform’s own can be turned off and read by a screen reader. Many people use both. See [how to add captions](/blog/how-to-add-captions-to-short-videos).' },
    ],
  },
  'ai-virtual-try-on': {
    sections: [
      {
        title: 'Photos that give a fair result',
        body: ['For the person: standing, arms a little away from the body, in tight clothes. For the garment: flat or on a hanger, the whole piece, no folds over the print.'],
      },
      {
        title: 'What a try-on cannot tell you',
        body: ['It shows how a color and a cut look on a body. It does not know the size, the stretch or the weight of the fabric. A shop should say so next to the picture, and should keep real photos of the product on the page.'],
      },
    ],
    faq: [{ q: 'Can I make a video of the outfit?', a: 'Yes. Use the result as the first frame in Create and ask for a slow turn. See [image to video prompts](/blog/image-to-video-prompts).' }],
  },
  'url-to-video-ad': {
    sections: [
      {
        title: 'Give it a good page',
        body: ['The app reads the name, the short description and the main picture. If the picture has a model, a banner or three products in it, the ad gets them too. Use the page of one product with a clear photo.'],
      },
      {
        title: 'From one ad to a test',
        body: ['One ad tells you little. Make three with different first seconds and the same product. For ads with a person who talks, use [AI UGC ads](/use-cases/ai-ugc-ads), and write the claim down first in a [UGC brief](/templates/ugc-brief).'],
      },
    ],
    faq: [{ q: 'Does it work with Shopify and Amazon pages?', a: 'It reads public product pages. A page that needs a sign-in or blocks robots does not work. Then add the photo yourself in the [product photo app](/apps/ai-product-photo).' }],
  },
};
