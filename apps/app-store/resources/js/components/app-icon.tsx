import {
    Brush,
    Clapperboard,
    Code,
    FileText,
    Gamepad2,
    Globe,
    GraduationCap,
    type LucideIcon,
    MessageCircle,
    Package,
    Wrench,
} from 'lucide-react';
import {
    type SimpleIcon,
    siAlacritty,
    siAnki,
    siAudacity,
    siBitwarden,
    siBlender,
    siBrave,
    siCalibreweb,
    siDbeaver,
    siDiscord,
    siElement,
    siFilezilla,
    siFirefoxbrowser,
    siFreecad,
    siGimp,
    siGodotengine,
    siGooglechrome,
    siHeroicgameslauncher,
    siInkscape,
    siKdenlive,
    siKeepassxc,
    siKrita,
    siLibreoffice,
    siLocalsend,
    siLutris,
    siMpv,
    siObsidian,
    siObsstudio,
    siOnlyoffice,
    siQbittorrent,
    siSignal,
    siSpotify,
    siSteam,
    siTelegram,
    siThunderbird,
    siVivaldi,
    siVlcmediaplayer,
    siVscodium,
    siZedindustries,
    siZoom,
    siZotero,
} from 'simple-icons';

import type { Category } from '@/lib/types';

/** Logos by freedesktop icon name. Other apps show the icon of their category. */
const LOGOS: Record<string, SimpleIcon> = {
    Alacritty: siAlacritty,
    anki: siAnki,
    audacity: siAudacity,
    bitwarden: siBitwarden,
    blender: siBlender,
    'brave-browser': siBrave,
    'calibre-gui': siCalibreweb,
    chromium: siGooglechrome,
    'com.heroicgameslauncher.hgl': siHeroicgameslauncher,
    'com.obsproject.Studio': siObsstudio,
    dbeaver: siDbeaver,
    discord: siDiscord,
    element: siElement,
    filezilla: siFilezilla,
    firefox: siFirefoxbrowser,
    gimp: siGimp,
    godot: siGodotengine,
    kdenlive: siKdenlive,
    keepassxc: siKeepassxc,
    krita: siKrita,
    'libreoffice-startcenter': siLibreoffice,
    localsend: siLocalsend,
    mpv: siMpv,
    'net.lutris.Lutris': siLutris,
    obsidian: siObsidian,
    'onlyoffice-desktopeditors': siOnlyoffice,
    'org.freecad.FreeCAD': siFreecad,
    'org.inkscape.Inkscape': siInkscape,
    'org.telegram.desktop': siTelegram,
    qbittorrent: siQbittorrent,
    'signal-desktop': siSignal,
    'spotify-client': siSpotify,
    steam: siSteam,
    thunderbird: siThunderbird,
    vivaldi: siVivaldi,
    vlc: siVlcmediaplayer,
    vscode: siVscodium,
    zed: siZedindustries,
    Zoom: siZoom,
    zotero: siZotero,
};

const CATEGORY_ICONS: Record<Category, LucideIcon> = {
    internet: Globe,
    office: FileText,
    media: Clapperboard,
    graphics: Brush,
    communication: MessageCircle,
    games: Gamepad2,
    education: GraduationCap,
    development: Code,
    utilities: Wrench,
};

/** Black on light colours, white on dark ones. */
function inkOn(hex: string): string {
    const [red = 0, green = 0, blue = 0] = [0, 2, 4].map((at) => Number.parseInt(hex.slice(at, at + 2), 16));
    return red * 0.299 + green * 0.587 + blue * 0.114 > 160 ? '#000' : '#fff';
}

export function AppIcon({ icon, category }: { icon?: string; category?: Category }) {
    const logo = icon ? LOGOS[icon] : undefined;
    if (logo) {
        return (
            <span
                aria-hidden
                className="grid size-10 shrink-0 place-items-center rounded-lg dark:ring-1 dark:ring-white/10"
                style={{ backgroundColor: `#${logo.hex}`, color: inkOn(logo.hex) }}
            >
                <svg viewBox="0 0 24 24" className="size-5.5 fill-current">
                    <path d={logo.path} />
                </svg>
            </span>
        );
    }
    const Icon = category ? CATEGORY_ICONS[category] : Package;
    return (
        <span aria-hidden className="grid size-10 shrink-0 place-items-center rounded-lg bg-muted">
            <Icon className="size-5 text-muted-foreground" />
        </span>
    );
}
