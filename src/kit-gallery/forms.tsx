// Form specimens: `?theme=light&page=forms`. The native gallery draws the
// same layout (`kit-gallery -- --page forms`).
import { CopyIcon, SearchIcon } from 'lucide-react';

import {
    Field,
    FieldDescription,
    FieldError,
    FieldGroup,
    FieldLabel
} from '@/ui/shadcn/field';
import { Input } from '@/ui/shadcn/input';
import {
    InputGroup,
    InputGroupAddon,
    InputGroupButton,
    InputGroupInput,
    InputGroupText
} from '@/ui/shadcn/input-group';
import {
    NumberField,
    NumberFieldDecrement,
    NumberFieldGroup,
    NumberFieldIncrement,
    NumberFieldInput,
    NumberFieldScrubArea
} from '@/ui/shadcn/number-field';
import { Slider } from '@/ui/shadcn/slider';
import { Switch } from '@/ui/shadcn/switch';

export function FormSpecimens() {
    return (
        <div className="flex w-80 flex-col gap-8">
            <FieldGroup>
                <Field>
                    <FieldLabel htmlFor="f-name">Display name</FieldLabel>
                    <Input id="f-name" defaultValue="Ayla" />
                    <FieldDescription>Shown to your friends.</FieldDescription>
                </Field>
                <Field data-invalid>
                    <FieldLabel htmlFor="f-port">Port</FieldLabel>
                    <Input id="f-port" aria-invalid defaultValue="99999" />
                    <FieldError>Use a port below 65536.</FieldError>
                </Field>
                <Field orientation="horizontal">
                    <Switch id="f-start" defaultChecked />
                    <FieldLabel htmlFor="f-start">
                        Start with Windows
                    </FieldLabel>
                </Field>
            </FieldGroup>
            <div className="flex flex-col gap-3">
                <InputGroup>
                    <InputGroupInput placeholder="Search friends" />
                    <InputGroupAddon>
                        <SearchIcon />
                    </InputGroupAddon>
                </InputGroup>
                <InputGroup>
                    <InputGroupAddon>
                        <InputGroupText>https://</InputGroupText>
                    </InputGroupAddon>
                    <InputGroupInput defaultValue="vrchat.com/home" />
                    <InputGroupAddon align="inline-end">
                        <InputGroupButton size="icon-xs">
                            <CopyIcon />
                        </InputGroupButton>
                    </InputGroupAddon>
                </InputGroup>
            </div>
            <div className="flex items-end gap-6">
                <NumberField defaultValue={4} className="w-32">
                    <NumberFieldGroup>
                        <NumberFieldDecrement />
                        <NumberFieldInput />
                        <NumberFieldIncrement />
                    </NumberFieldGroup>
                </NumberField>
                <NumberField
                    defaultValue={16}
                    min={1}
                    max={80}
                    className="w-32"
                >
                    <NumberFieldScrubArea label="Players" />
                    <NumberFieldGroup>
                        <NumberFieldDecrement />
                        <NumberFieldInput />
                        <NumberFieldIncrement />
                    </NumberFieldGroup>
                </NumberField>
            </div>
            <div className="flex flex-col gap-6">
                <Slider defaultValue={[40]} />
                <Slider defaultValue={[20, 80]} />
            </div>
        </div>
    );
}
