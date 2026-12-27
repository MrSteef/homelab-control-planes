import { Check, CircleMinus, Download, type LucideIcon, Trash2, Undo2 } from 'lucide-react';

import { AppIcon } from '@/components/app-icon';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card } from '@/components/ui/card';
import { useAction } from '@/hooks/use-action';
import { type PackageState, stateOf } from '@/lib/packages';
import type { CatalogPackage, UserApps } from '@/lib/types';

const BADGES: Record<PackageState, { text: string; icon?: LucideIcon; variant: 'default' | 'secondary' | 'outline' }> =
    {
        installed: { text: 'Installed', icon: Check, variant: 'default' },
        in_profile: { text: 'Included in profile', icon: Check, variant: 'secondary' },
        removed: { text: 'Removed from profile', icon: CircleMinus, variant: 'outline' },
        available: { text: 'Available', variant: 'outline' },
    };

/** One app, and the one thing that makes sense to do with it. */
export function AppCard({
    attr,
    details,
    apps,
    user,
}: {
    attr: string;
    /** `null` if the catalog does not know it. */
    details: CatalogPackage | null;
    apps: UserApps;
    user: string;
}) {
    const action = useAction();
    const name = details?.name ?? attr;
    const state = stateOf(attr, apps);
    const badge = BADGES[state];
    const url = `/users/${user}/packages/${encodeURIComponent(attr)}`;

    return (
        <Card className="gap-3 p-4">
            <div className="flex items-start gap-3">
                <AppIcon icon={details?.icon} category={details?.category} />
                <div className="grid min-w-0 gap-1">
                    <h3 className="truncate leading-tight font-medium" title={attr}>
                        {name}
                    </h3>
                    <Badge variant={badge.variant} className={state === 'available' ? 'text-muted-foreground' : ''}>
                        {badge.icon && <badge.icon />}
                        {badge.text}
                    </Badge>
                </div>
            </div>
            <p className="grow text-sm text-muted-foreground">
                {details?.description ?? 'Package from Nixpkgs, not in the list of apps.'}
            </p>
            {action.failure && (
                <p role="alert" className="text-sm text-destructive-foreground">
                    {action.failure.message}
                </p>
            )}
            {state === 'available' && (
                <Button
                    size="sm"
                    disabled={action.isBusy}
                    aria-label={`Install ${name}`}
                    onClick={() => action.run('put', url)}
                >
                    <Download /> Install
                </Button>
            )}
            {(state === 'installed' || state === 'in_profile') && (
                <Button
                    size="sm"
                    variant="outline"
                    disabled={action.isBusy}
                    aria-label={`Remove ${name}`}
                    onClick={() => action.run('delete', url)}
                >
                    <Trash2 /> Remove
                </Button>
            )}
            {state === 'removed' && (
                <Button
                    size="sm"
                    variant="outline"
                    disabled={action.isBusy}
                    aria-label={`Reset ${name} to the profile default`}
                    onClick={() => action.run('post', `${url}/reset`)}
                >
                    <Undo2 /> Reset to default
                </Button>
            )}
        </Card>
    );
}
