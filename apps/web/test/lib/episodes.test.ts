/** The episodes: one clock for the scenes, the lines and the sounds. */
import { test } from 'node:test';
import assert from 'node:assert/strict';

import { EPISODE, EPISODES, LIVE_EPISODE } from '../../src/data/episodes';
import { en } from '../../src/i18n/en';

const all = Object.values(EPISODES);

test('the live episode is finished: a clip, a still for each scene, a mix', () => {
  assert.equal(EPISODE, EPISODES[LIVE_EPISODE]);
  assert.ok(EPISODE.clip && EPISODE.peaks);
  for (const { still } of EPISODE.scenes) assert.ok(still);
});

test('a story with no footage has no clip and shows a storyboard', () => {
  for (const episode of all.filter(({ clip }) => !clip)) {
    assert.ok(!episode.peaks && episode.cues?.length, episode.id);
    for (const scene of episode.scenes) assert.ok(scene.board && !scene.still, episode.id);
  }
});

test('every scene, line and sound is inside the episode and in order', () => {
  for (const { id, seconds, scenes, lines, cues = [] } of all) {
    for (const list of [scenes, lines, cues]) {
      list.forEach(({ at }, i) => assert.ok(at < seconds && (i === 0 || at > list[i - 1].at), `${id}: ${at}`));
    }
    for (const { at, to } of lines) assert.ok(to > at && to <= seconds, `${id}: ${at}`);
  }
});

test('who speaks is in the cast, and every episode has its words', () => {
  for (const { id, cast, lines } of all) {
    assert.equal(new Set(cast).size, 5, id);
    for (const { who } of lines) assert.ok(who === null || cast.includes(who), id);
    assert.ok(en.home.story.episodes[id].idea && en.home.story.episodes[id].title, id);
  }
});
