import { router } from '@inertiajs/react';
import { CircleAlert, RefreshCw } from 'lucide-react';

import { Page } from '@/components/page';
import { type Grid, RecencyGrid, RecencyLegend } from '@/components/recency-grid';
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { ago } from '@/lib/format';

type Deployment = {
    deployed_commit_sha: string | null;
    deployed_at: number | null;
    succeeded: boolean;
};

type Props = {
    matrix: { generated_at: number; devices: Grid; web_apps: Grid } | null;
    /** Why there is no matrix. */
    error: string | null;
    deployment: Deployment | null;
};

const short = (sha: string) => sha.slice(0, 7);

function DeviceVersion({ sha, deployed }: { sha: string | null; deployed: string | null | undefined }) {
    if (!sha) {
        return <span className="block text-xs font-normal text-muted-foreground">No version yet</span>;
    }
    const state = !deployed ? '' : sha === deployed ? ' ✓' : ' (behind)';
    return (
        <span className="block font-mono text-xs font-normal text-muted-foreground">
            {short(sha)}
            {state}
        </span>
    );
}

function ServerVersion({ deployment }: { deployment: Deployment }) {
    const { deployed_commit_sha: sha, deployed_at, succeeded } = deployment;
    if (!sha) {
        return 'The server has not deployed anything yet.';
    }
    return (
        <>
            The server runs <span className="font-mono">{short(sha)}</span>
            {deployed_at && `, deployed ${ago(deployed_at)}`}.{!succeeded && ' The last deployment failed.'}
        </>
    );
}

export default function Fleet({ matrix, error, deployment }: Props) {
    return (
        <Page
            title="Fleet"
            description="When everyone last used each device and web app."
            actions={
                <Button variant="outline" onClick={() => router.reload()}>
                    <RefreshCw /> Refresh
                </Button>
            }
        >
            {matrix ? (
                <>
                    <RecencyLegend />
                    <Card>
                        <CardHeader>
                            <CardTitle>Devices</CardTitle>
                            {deployment && (
                                <CardDescription>
                                    <ServerVersion deployment={deployment} />
                                </CardDescription>
                            )}
                        </CardHeader>
                        <CardContent>
                            <RecencyGrid
                                grid={matrix.devices}
                                columnNote={(device) => (
                                    <DeviceVersion
                                        sha={device.device_commit_sha}
                                        deployed={deployment?.deployed_commit_sha}
                                    />
                                )}
                            />
                        </CardContent>
                    </Card>
                    <Card>
                        <CardHeader>
                            <CardTitle>Web apps</CardTitle>
                        </CardHeader>
                        <CardContent>
                            <RecencyGrid grid={matrix.web_apps} />
                        </CardContent>
                    </Card>
                </>
            ) : (
                <Alert>
                    <CircleAlert />
                    <AlertTitle>The presence service cannot be reached</AlertTitle>
                    <AlertDescription>{error}</AlertDescription>
                </Alert>
            )}
        </Page>
    );
}
