/**
 * Shows a clip through a canvas. Chrome halves the picture rate of a whole page as soon as two videos
 * play side by side in it, and then everything that moves on the page stutters. A canvas is no video to
 * Chrome, so the page keeps its full rate. Other browsers show the video itself.
 */
interface Brands {
  readonly brands?: readonly { readonly brand: string }[];
}

const chromium = (): boolean => (navigator as Navigator & { userAgentData?: Brands }).userAgentData?.brands?.some(({ brand }) => brand === 'Chromium') ?? false;

const known = new WeakSet<HTMLVideoElement>();

/** Call it for each clip on a tile or a card before it plays. */
export function onScreen(video: HTMLVideoElement): void {
  if (known.has(video) || !('requestVideoFrameCallback' in video) || !chromium()) return;
  known.add(video);
  const canvas = document.createElement('canvas');
  const target = canvas.getContext('2d', { alpha: false });
  if (!target) return;
  canvas.className = 'lt-screen';
  canvas.setAttribute('aria-hidden', 'true');
  const draw = () => {
    if (canvas.width !== video.videoWidth || canvas.height !== video.videoHeight) {
      canvas.width = video.videoWidth;
      canvas.height = video.videoHeight;
    }
    target.drawImage(video, 0, 0);
    if (!canvas.isConnected) {
      // Under the video, so the clip with sound still lies on top.
      video.before(canvas);
      video.style.visibility = 'hidden';
    }
    video.requestVideoFrameCallback(draw);
  };
  video.requestVideoFrameCallback(draw);
}
