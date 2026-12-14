alter table social_accounts
    drop constraint social_accounts_platform_valid,
    add constraint social_accounts_platform_valid
        check (platform in ('tiktok', 'instagram', 'youtube', 'vicevox')),
    add column vicevox_platform text,
    add constraint social_accounts_vicevox_platform
        check ((platform = 'vicevox') = (vicevox_platform is not null));

alter table post_targets
    drop constraint post_targets_platform_valid,
    add constraint post_targets_platform_valid
        check (platform in ('tiktok', 'instagram', 'youtube', 'vicevox')),
    add column visibility text check (visibility in ('public', 'followers', 'private', 'unlisted')),
    add column destination text;
