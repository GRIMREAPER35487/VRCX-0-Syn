// Code blocks as the app shows them (HighlightedCodeBlock, `size="sm"`):
// `?page=code` has the account dialog's raw JSON, the MCP guide's bash
// command (wrapped) and its TOML snippet. The native gallery draws the
// same blocks with its own tokenizer.
// The app's i18n instance (English), for the block's own labels.
import '@/services/i18nService';
import { HighlightedCodeBlock } from '@/components/HighlightedCodeBlock';

export const CODE_JSON = `{
  "id": "usr_c1644b5b-3ca4-45b4-97c6-a2a0de70d469",
  "displayName": "Ayla",
  "ageVerified": true,
  "accountDeletionDate": null,
  "friendCount": 128,
  "tags": ["system_trust_basic", "language_eng"]
}`;

export const CODE_BASH = `claude mcp add --transport http vrcx-0 http://127.0.0.1:39421/mcp --header "Authorization: Bearer 3f9c2a"`;

export const CODE_TOML = `[mcp_servers.vrcx-0]
url = "http://127.0.0.1:39421/mcp"
http_headers = { "Authorization" = "Bearer 3f9c2a" }`;

function Caption({ children }: { children: string }) {
    return (
        <div className="text-muted-foreground text-xs font-medium">
            {children}
        </div>
    );
}

export function CodeSpecimens() {
    return (
        <div className="flex w-[460px] flex-col gap-6">
            <section className="flex flex-col gap-2">
                <Caption>Raw data (JSON)</Caption>
                <HighlightedCodeBlock
                    code={CODE_JSON}
                    language="json"
                    size="sm"
                />
            </section>
            <section className="flex flex-col gap-2">
                <Caption>Claude Code (bash, wrapped)</Caption>
                <HighlightedCodeBlock
                    code={CODE_BASH}
                    language="bash"
                    size="sm"
                    wrap
                />
            </section>
            <section className="flex flex-col gap-2">
                <Caption>Codex (TOML)</Caption>
                <HighlightedCodeBlock
                    code={CODE_TOML}
                    language="toml"
                    size="sm"
                    wrap
                />
            </section>
        </div>
    );
}

export const CODE_PAGES = ['code'];
