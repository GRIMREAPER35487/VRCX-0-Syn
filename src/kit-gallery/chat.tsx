// The assistant transcript's messages (AssistantMessage): `?page=chat` has a
// user message (muted bubble on the pressed surface, right-aligned), an
// assistant reply (ghost bubble, paragraphs as AssistantMarkdown spaces
// them) and an error bubble, `gap-6` apart as in AssistantTranscript. The
// native gallery draws the same transcript.
import { Bubble, BubbleContent } from '@/ui/shadcn/bubble';
import { Message, MessageContent } from '@/ui/shadcn/message';

export function ChatSpecimens() {
    return (
        <div className="flex w-[480px] flex-col gap-6">
            <Message align="end">
                <MessageContent>
                    <Bubble
                        align="end"
                        variant="muted"
                        className="*:data-[slot=bubble-content]:bg-(--state-pressed-surface)"
                    >
                        <BubbleContent>
                            Which of my friends are in public instances right
                            now?
                        </BubbleContent>
                    </Bubble>
                </MessageContent>
            </Message>
            <Message align="start">
                <MessageContent>
                    <Bubble align="start" variant="ghost">
                        <BubbleContent>
                            <p className="my-1 first:mt-0 last:mb-0">
                                Three friends are in public instances: Ayla and
                                Black Cat are in The Great Pug, and Mochi is in
                                Midnight Rooftop.
                            </p>
                            <p className="my-1 first:mt-0 last:mb-0">
                                The Great Pug has 18 of 32 players.
                            </p>
                        </BubbleContent>
                    </Bubble>
                </MessageContent>
            </Message>
            <Message align="start">
                <MessageContent>
                    <Bubble align="start" variant="destructive">
                        <BubbleContent>
                            The request timed out. Try again.
                        </BubbleContent>
                    </Bubble>
                </MessageContent>
            </Message>
        </div>
    );
}

export const CHAT_PAGES = ['chat'];
