import { SelectBox } from '@/components/form';
import { parseSetting, SETTING_NAMES, settingChoices } from '@/lib/settings';
import type { SettingKey, SettingsValues } from '@/lib/types';

/** Chooses the value of one setting. */
export function SettingSelect({
    name,
    value,
    onChange,
    className,
    id,
}: {
    name: SettingKey;
    value: SettingsValues[SettingKey];
    onChange: (value: SettingsValues[SettingKey]) => void;
    className?: string;
    id?: string;
}) {
    return (
        <SelectBox
            id={id}
            label={SETTING_NAMES[name]}
            className={className}
            value={String(value)}
            options={settingChoices(name, value)}
            onChange={(next) => onChange(parseSetting(name, next))}
        />
    );
}
