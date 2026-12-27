import { router } from '@inertiajs/react';
import { CircleAlert } from 'lucide-react';
import { type ComponentProps, type FormEvent, type ReactNode, useId, useState } from 'react';

import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import type { Action, Failure } from '@/hooks/use-action';
import { cn } from '@/lib/utils';

export function TextField({
    label,
    hint,
    value,
    onChange,
    className,
    ...props
}: {
    label: string;
    hint?: ReactNode;
    value: string;
    onChange: (value: string) => void;
} & Omit<ComponentProps<typeof Input>, 'value' | 'onChange' | 'id'>) {
    const id = useId();
    return (
        <div className={cn('grid content-start gap-2', className)}>
            <Label htmlFor={id}>{label}</Label>
            <Input id={id} value={value} onChange={(event) => onChange(event.currentTarget.value)} {...props} />
            {hint && <p className="text-xs text-muted-foreground">{hint}</p>}
        </div>
    );
}

/** A list of short values, separated by commas. */
export function ListField({
    value,
    onChange,
    ...props
}: Omit<ComponentProps<typeof TextField>, 'value' | 'onChange'> & {
    value: string[];
    onChange: (value: string[]) => void;
}) {
    // Keeps a comma that was only just typed.
    const [text, setText] = useState(value.join(', '));
    return (
        <TextField
            value={text}
            onChange={(next) => {
                setText(next);
                onChange(
                    next
                        .split(',')
                        .map((item) => item.trim())
                        .filter(Boolean),
                );
            }}
            {...props}
        />
    );
}

export type Option<T extends string = string> = { value: T; label: string };

export function SelectBox<T extends string>({
    label,
    value,
    options,
    onChange,
    className,
    id,
}: {
    /** Read to people who cannot see the page. */
    label: string;
    value: T;
    options: Option<T>[];
    onChange: (value: T) => void;
    className?: string;
    id?: string;
}) {
    return (
        <Select<string> value={value} onValueChange={(next) => next !== null && onChange(next as T)}>
            <SelectTrigger id={id} aria-label={label} className={cn('w-full', className)}>
                <SelectValue>{options.find((option) => option.value === value)?.label ?? value}</SelectValue>
            </SelectTrigger>
            <SelectContent>
                {options.map((option) => (
                    <SelectItem key={option.value} value={option.value}>
                        {option.label}
                    </SelectItem>
                ))}
            </SelectContent>
        </Select>
    );
}

export function SelectField<T extends string>({
    className,
    hint,
    ...props
}: ComponentProps<typeof SelectBox<T>> & { hint?: ReactNode }) {
    const id = useId();
    return (
        <div className={cn('grid content-start gap-2', className)}>
            <Label htmlFor={id}>{props.label}</Label>
            <SelectBox<T> id={id} {...props} />
            {hint && <p className="text-xs text-muted-foreground">{hint}</p>}
        </div>
    );
}

export function CheckField({
    label,
    hint,
    checked,
    onChange,
    disabled,
}: {
    label: ReactNode;
    hint?: ReactNode;
    checked: boolean;
    onChange: (checked: boolean) => void;
    disabled?: boolean;
}) {
    const id = useId();
    return (
        <div className="flex items-start gap-2">
            <Checkbox
                id={id}
                checked={checked}
                disabled={disabled}
                onCheckedChange={(next) => onChange(next === true)}
                className="mt-px"
            />
            <div className="grid gap-1">
                <Label htmlFor={id} className="font-normal">
                    {label}
                </Label>
                {hint && <p className="text-xs text-muted-foreground">{hint}</p>}
            </div>
        </div>
    );
}

export function FieldGroup({ legend, children }: { legend: string; children: ReactNode }) {
    return (
        <fieldset className="grid gap-3">
            <legend className="mb-3 text-sm font-medium">{legend}</legend>
            {children}
        </fieldset>
    );
}

export function FailureNote({ failure }: { failure: Failure | null }) {
    if (!failure) {
        return null;
    }
    return (
        <Alert variant="destructive">
            <CircleAlert />
            <AlertTitle className="line-clamp-none">
                {failure.is_conflict ? 'Someone else changed this in the meantime.' : failure.message}
            </AlertTitle>
            {(failure.is_conflict || failure.details.length > 0) && (
                <AlertDescription>
                    {failure.details.map((detail) => (
                        <p key={detail} className="break-words">
                            {detail}
                        </p>
                    ))}
                    {failure.is_conflict && (
                        <>
                            <p>Nothing was saved. Load the latest version and make your change again.</p>
                            <Button type="button" size="sm" variant="outline" onClick={() => router.reload()}>
                                Load latest version
                            </Button>
                        </>
                    )}
                </AlertDescription>
            )}
        </Alert>
    );
}

export function FormDialog({
    title,
    description,
    submit,
    action,
    onSubmit,
    onClose,
    isDangerous = false,
    className,
    children,
}: {
    title: string;
    description?: ReactNode;
    /** What the button says. */
    submit: string;
    action: Action;
    onSubmit: () => void;
    onClose: () => void;
    isDangerous?: boolean;
    className?: string;
    children?: ReactNode;
}) {
    const send = (event: FormEvent) => {
        event.preventDefault();
        onSubmit();
    };
    return (
        <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContent className={cn('max-h-[calc(100dvh-2rem)] overflow-y-auto', className)}>
                <form onSubmit={send} className="grid gap-6">
                    <DialogHeader>
                        <DialogTitle>{title}</DialogTitle>
                        {description && <DialogDescription>{description}</DialogDescription>}
                    </DialogHeader>
                    {children}
                    <FailureNote failure={action.failure} />
                    <DialogFooter>
                        <Button type="button" variant="outline" onClick={onClose}>
                            Cancel
                        </Button>
                        <Button type="submit" variant={isDangerous ? 'destructive' : 'default'} disabled={action.isBusy}>
                            {submit}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}

/** A dialog for something that is stored, but never shown again. */
export function SecretDialog({
    title,
    description,
    label,
    url,
    action,
    onClose,
}: {
    title: string;
    description: ReactNode;
    label: string;
    url: string;
    action: Action;
    onClose: () => void;
}) {
    const [password, setPassword] = useState('');
    return (
        <FormDialog
            title={title}
            description={description}
            submit="Store"
            action={action}
            onSubmit={() => action.run('put', url, { password }, onClose)}
            onClose={onClose}
        >
            <TextField
                label={label}
                type="password"
                autoComplete="new-password"
                required
                value={password}
                onChange={setPassword}
            />
        </FormDialog>
    );
}
