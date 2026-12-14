/** A line icon from `icons.ts`, for React islands. Decorative: the label next to it names the thing. */
import { ICONS, type IconName } from './icons';

interface Props {
  readonly name: IconName;
  readonly size?: number;
  readonly className?: string;
}

export default function Icon({ name, size = 16, className }: Props) {
  return (
    <svg
      className={className ? `lt-icon ${className}` : 'lt-icon'}
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={2}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
      // Static markup from `icons.ts`, never user data.
      dangerouslySetInnerHTML={{ __html: ICONS[name] }}
    />
  );
}
