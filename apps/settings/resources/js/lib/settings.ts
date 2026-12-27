import type { SettingKey, SettingsValues } from '@/lib/types';

export const SETTING_NAMES: Record<SettingKey, string> = {
    theme: 'Theme',
    ui_scale: 'Text size',
    browser: 'Browser',
    language: 'Language',
    keyboard_layout: 'Keyboard',
    timezone: 'Time zone',
};

export const SETTING_KEYS = Object.keys(SETTING_NAMES) as SettingKey[];

type Choice = { value: string; label: string };

const languages = new Intl.DisplayNames('en', { type: 'language', languageDisplay: 'standard' });

function languageName(locale: string): string {
    try {
        return languages.of(locale.replace('_', '-')) ?? locale;
    } catch {
        return locale;
    }
}

const KEYBOARDS: Record<string, string> = {
    us: 'US',
    'us-intl': 'US international',
    gb: 'British',
    nl: 'Dutch',
    be: 'Belgian',
    de: 'German',
    fr: 'French',
    es: 'Spanish',
    it: 'Italian',
    pl: 'Polish',
    pt: 'Portuguese',
    tr: 'Turkish',
};

const LOCALES = [
    'nl_NL',
    'nl_BE',
    'en_US',
    'en_GB',
    'de_DE',
    'fr_FR',
    'es_ES',
    'it_IT',
    'pl_PL',
    'pt_PT',
    'tr_TR',
    'uk_UA',
];

const SCALES = Array.from({ length: 26 }, (_, step) => (75 + step * 5) / 100);

const THEMES = { light: 'Light', dark: 'Dark', system: 'Like the device' };

const BROWSERS = { firefox: 'Firefox', chromium: 'Chromium', brave: 'Brave' };

const choicesOf = (names: Record<string, string>): Choice[] =>
    Object.entries(names).map(([value, label]) => ({ value, label }));

const CHOICES: Record<SettingKey, Choice[]> = {
    theme: choicesOf(THEMES),
    ui_scale: SCALES.map((scale) => ({ value: String(scale), label: `${Math.round(scale * 100)}%` })),
    browser: choicesOf(BROWSERS),
    language: LOCALES.map((value) => ({ value, label: languageName(value) })),
    keyboard_layout: choicesOf(KEYBOARDS),
    timezone: Intl.supportedValuesOf('timeZone').map((value) => ({ value, label: value.replaceAll('_', ' ') })),
};

/** What can be chosen, including a current value that is not on our list. */
export function settingChoices(key: SettingKey, current: SettingsValues[SettingKey]): Choice[] {
    const choices = CHOICES[key];
    const value = String(current);
    return choices.some((choice) => choice.value === value)
        ? choices
        : [{ value, label: settingLabel(key, current) }, ...choices];
}

export function settingLabel(key: SettingKey, value: SettingsValues[SettingKey]): string {
    const choice = CHOICES[key].find((candidate) => candidate.value === String(value));
    return choice?.label ?? (key === 'language' ? languageName(String(value)) : String(value));
}

/** The opposite of `String(value)`. */
export function parseSetting(key: SettingKey, value: string): SettingsValues[SettingKey] {
    return key === 'ui_scale' ? Number(value) : value;
}
