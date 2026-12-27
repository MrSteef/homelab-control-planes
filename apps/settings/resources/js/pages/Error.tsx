import { Link } from '@inertiajs/react';

import { Page } from '@/components/page';
import { Button } from '@/components/ui/button';

const TITLES: Record<number, string> = {
    403: 'No access',
    404: 'Page not found',
};

export default function ErrorPage({ error }: { error: { status: number; message: string } }) {
    const title = TITLES[error.status] ?? `Error ${error.status}`;
    return (
        <Page title={title} description={error.status === 404 ? 'Nothing is here.' : error.message}>
            <div>
                <Button variant="outline" render={<Link href="/" />}>
                    Go to my settings
                </Button>
            </div>
        </Page>
    );
}
