/** The engagement rate calculator: a post's numbers in, two rates and what carries them out. */
import { useState } from 'react';
import { ACTIONS, engagement, percentLabel, type PostNumbers } from '../../lib/tools/engagement';
import NumberField, { amount } from './NumberField';

type Field = keyof PostNumbers;

const LABELS: Readonly<Record<Field, string>> = {
  views: 'Views',
  followers: 'Followers',
  likes: 'Likes',
  comments: 'Comments',
  shares: 'Shares',
  saves: 'Saves',
};
const FIELDS: readonly Field[] = ['views', 'followers', ...ACTIONS];

const START: Readonly<Record<Field, string>> = {
  views: '24000',
  followers: '6200',
  likes: '1150',
  comments: '84',
  shares: '210',
  saves: '160',
};

export default function EngagementRate() {
  const [values, setValues] = useState(START);
  const post = Object.fromEntries(FIELDS.map((field) => [field, amount(values[field])])) as Record<Field, number>;
  const { total, byViews, byFollowers, reach, top } = engagement(post);

  return (
    <div className="lt-tool">
      <div className="lt-tool-in">
        <div className="lt-tool-pair">
          {FIELDS.map((field) => (
            <NumberField key={field} label={LABELS[field]} value={values[field]} onChange={(value) => setValues({ ...values, [field]: value })} />
          ))}
        </div>
      </div>

      <div className="lt-tool-out" aria-live="polite">
        <p className="lt-tool-figure">{byViews === null ? '0%' : percentLabel(byViews)}</p>
        <p>{byViews === null ? 'Add the views to get a rate.' : 'of the views led to an action'}</p>
        <dl className="lt-tool-lines">
          <div>
            <dt>By followers</dt>
            <dd>{byFollowers === null ? 'Add the followers' : percentLabel(byFollowers)}</dd>
          </div>
          <div>
            <dt>Actions</dt>
            <dd>{total.toLocaleString('en-US')}</dd>
          </div>
          {top && (
            <div>
              <dt>Largest part</dt>
              <dd>
                {LABELS[top.action]}, {percentLabel(top.share)}
              </dd>
            </div>
          )}
          {reach !== null && (
            <div>
              <dt>Views for each follower</dt>
              <dd>{reach.toFixed(1)}</dd>
            </div>
          )}
        </dl>
      </div>
    </div>
  );
}
