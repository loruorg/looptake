-- When a YouTube channel last refused a custom thumbnail (`thumbnails.set` answers 403
-- `forbidden` until the channel is verified by phone). Publishing skips the call while it is set;
-- a token refresh or a reconnect clears it, so a channel verified since is asked again.
alter table social_accounts add column thumbnails_refused_at timestamptz;
