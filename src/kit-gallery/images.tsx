// Entity avatars (EntityAvatar) with images, without (fallback icons) and
// with a broken image. `?page=images`; the native gallery loads the same
// data URLs through its image store.
import {
    EntityAvatar,
    type EntityAvatarKind,
    type EntityAvatarSize
} from '@/components/EntityAvatar';

export const IMAGES_PAGES = ['images'];

export const IMAGE_WORLD =
    'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAEAAAAAwCAIAAAAuKetIAAAAWElEQVR42u3VIQ0AIBRAQUpQgBSkoSkSRyCGogAW8cdtr8Cpl2pfoUsAAAAAAM8Be+ZrAAAAAAB/AJwYAAAAAAAAAADgDaCMFjoAAAAAAAAAAAAAAICwgAM+sSStMAUNPQAAAABJRU5ErkJggg==';
export const IMAGE_AVATAR =
    'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAADAAAAAwCAIAAADYYG7QAAAAVElEQVR42u3WsQ0AIAgEQMZzAYdzA4ezt3UBLI0Fl1CScNXzsdpIZ/adzuv9AAICKgf6dfi2DwQEVA8kqYGAgPQhrwMISB+S1EBAQPqQ1wEEVBp0AM5x5XFIPEHRAAAAAElFTkSuQmCC';
export const IMAGE_BROKEN = 'data:image/png;base64,AAAA';

const KINDS: [EntityAvatarKind, string][] = [
    ['world', IMAGE_WORLD],
    ['avatar', IMAGE_AVATAR],
    ['group', IMAGE_AVATAR]
];

function Caption({ children }: { children: string }) {
    return (
        <div className="text-muted-foreground text-xs font-medium">
            {children}
        </div>
    );
}

function Row({
    caption,
    size,
    url
}: {
    caption: string;
    size: EntityAvatarSize;
    url?: string;
}) {
    return (
        <section className="flex flex-col gap-2">
            <Caption>{caption}</Caption>
            <div className="flex items-center gap-3">
                {KINDS.map(([kind, image]) => (
                    <EntityAvatar
                        key={kind}
                        kind={kind}
                        size={size}
                        imageUrl={url ?? image}
                    />
                ))}
            </div>
        </section>
    );
}

export function ImagesSpecimens() {
    return (
        <div className="flex w-[460px] flex-col gap-6">
            <Row caption="Images (lg)" size="lg" />
            <Row caption="Images (xl)" size="xl" />
            <Row caption="No image" size="lg" url="" />
            <Row caption="Broken image" size="lg" url={IMAGE_BROKEN} />
        </div>
    );
}
