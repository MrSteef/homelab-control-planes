import { router, usePage } from '@inertiajs/react';

import { SelectBox } from '@/components/form';
import type { UserOption } from '@/lib/types';

/** Lets an admin open the same page for someone else. */
export function UserPicker({ users, selected }: { users: UserOption[] | undefined; selected: string }) {
    const { url } = usePage();
    if (!users) {
        return null;
    }
    const path = url.split('?')[0] ?? '/';
    return (
        <SelectBox
            label="User"
            className="w-52"
            value={selected}
            options={users.map((user) => ({
                value: user.id,
                label: user.enabled ? user.display_name : `${user.display_name} (disabled)`,
            }))}
            onChange={(user) => router.get(path, { user }, { preserveState: false })}
        />
    );
}
