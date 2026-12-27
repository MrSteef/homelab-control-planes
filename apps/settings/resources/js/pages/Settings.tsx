import { usePage } from '@inertiajs/react';
import { Undo2 } from 'lucide-react';
import { useState } from 'react';

import { FailureNote } from '@/components/form';
import { Page } from '@/components/page';
import { SettingSelect } from '@/components/setting-select';
import { Button } from '@/components/ui/button';
import { Card } from '@/components/ui/card';
import { UserPicker } from '@/components/user-picker';
import { useAction } from '@/hooks/use-action';
import { SETTING_KEYS, SETTING_NAMES, settingLabel } from '@/lib/settings';
import type { SettingKey, SettingsValues, Subject, UserOption } from '@/lib/types';

type Props = {
    subject: Subject;
    /** Name of the settings profile. */
    profile: string;
    base: SettingsValues;
    overrides: Partial<SettingsValues>;
    etag: string;
    users?: UserOption[];
};

function SettingsForm({ subject, profile, base, overrides, etag }: Props) {
    const [draft, setDraft] = useState(overrides);
    const action = useAction();
    const isChanged = SETTING_KEYS.some((key) => draft[key] !== overrides[key]);

    const reset = (key: SettingKey) => {
        const { [key]: _, ...rest } = draft;
        setDraft(rest);
    };

    return (
        <form
            className="grid gap-4"
            onSubmit={(event) => {
                event.preventDefault();
                action.run('put', `/settings/${subject.id}`, { etag, overrides: draft });
            }}
        >
            <Card className="gap-0 divide-y py-0">
                {SETTING_KEYS.map((key) => {
                    const isOwn = draft[key] !== undefined;
                    return (
                        <div
                            key={key}
                            className="grid items-center gap-x-6 gap-y-2 px-6 py-4 sm:grid-cols-[1fr_16rem_9rem]"
                        >
                            <div className="grid gap-0.5">
                                <span className="text-sm font-medium">{SETTING_NAMES[key]}</span>
                                <span className="text-xs text-muted-foreground">
                                    {isOwn ? `Default is ${settingLabel(key, base[key])}` : `Default from ${profile}`}
                                </span>
                            </div>
                            <SettingSelect
                                name={key}
                                value={draft[key] ?? base[key]}
                                onChange={(value) => setDraft({ ...draft, [key]: value })}
                            />
                            {isOwn && (
                                <Button type="button" variant="ghost" size="sm" onClick={() => reset(key)}>
                                    <Undo2 /> Use default
                                </Button>
                            )}
                        </div>
                    );
                })}
            </Card>
            <FailureNote failure={action.failure} />
            <div className="flex items-center gap-4">
                <Button type="submit" disabled={!isChanged || action.isBusy}>
                    Save
                </Button>
                <p className="text-xs text-muted-foreground">
                    {isChanged ? 'You have unsaved changes.' : 'Devices pick up changes at their next update.'}
                </p>
            </div>
        </form>
    );
}

export default function Settings(props: Props) {
    const { user } = usePage().props;
    const isOwn = props.subject.id === user.id;
    return (
        <Page
            title={isOwn ? 'My settings' : `Settings of ${props.subject.display_name}`}
            description="How the desktop and the Chromebook look and behave."
            actions={<UserPicker users={props.users} selected={props.subject.id} />}
        >
            {/* Starts over with a new version of the settings. */}
            <SettingsForm key={props.etag} {...props} />
        </Page>
    );
}
