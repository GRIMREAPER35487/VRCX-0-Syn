import { configDefaults, defineConfig } from 'vitest/config';

// Only the release scripts are TypeScript now (`scripts/*.test.ts`).
export default defineConfig({
    test: {
        environment: 'node',
        include: ['scripts/**/*.test.ts'],
        exclude: [
            ...configDefaults.exclude,
            '.claude/**',
            'target/**',
            'vrcx/**'
        ]
    }
});
