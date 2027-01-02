/**
 * The text that the build checks read from a page.
 */
import assert from 'node:assert/strict';
import { describe, test } from 'node:test';

import { decode, renderedText, visibleText } from '../../scripts/lib/rendered-text.mjs';

describe('rendered text', () => {
  test('an entity is decoded once', () => {
    assert.equal(decode('Q&amp;A &lt;b&gt;'), 'Q&A <b>');
    assert.equal(decode('&amp;lt;b&amp;gt;'), '&lt;b&gt;');
    assert.equal(decode('&amp;quot;'), '&quot;');
  });

  test('code is left out, however its end tag is written', () => {
    for (const end of ['</script>', '</script >', '</SCRIPT\n>', '</script data-x="1">']) {
      assert.equal(visibleText(`<p>before</p><script type="module">let hidden = 1;${end}<p>after</p>`).trim(), 'before after', end);
    }
    assert.equal(visibleText('<style>.hidden{}</style ><p>after</p>').trim(), 'after');
  });

  test('the attributes that a reader sees count as rendered text only', () => {
    const html = '<p>A frame</p><img src="/a.png" alt="A street at night">';
    assert.match(renderedText(html), /A frame .*A street at night/);
    assert.equal(visibleText(html).trim(), 'A frame');
  });
});
