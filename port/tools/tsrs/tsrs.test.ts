import { expect, test } from 'bun:test';
import { useTsrs } from './tsrs.js';

const settings = (values: Record<string, unknown>) => ({ get: (name: string, fallback?: unknown) => values[name] ?? fallback });

test('the bundled tsrs is the default unless the window needs tsserver', () => {
	expect(useTsrs(settings({}), [])).toBe(true);
	expect(useTsrs(settings({ 'js/ts.experimental.useTsrs': false }), [])).toBe(false);
	expect(useTsrs(settings({}), [{ name: 'plugin' }])).toBe(false);
	for (const key of ['js/ts.tsdk.path', 'typescript.tsdk', 'js/ts.tsserver.node.path', 'typescript.tsserver.nodePath']) {
		expect(useTsrs(settings({ [key]: 'custom' }), [])).toBe(false);
	}
});
