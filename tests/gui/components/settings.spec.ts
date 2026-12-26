import { browser } from '@wdio/globals';
import { expect } from 'chai';

describe('Settings', () => {
	it('shows checkbox state and persists changes', async () => {
		await (await browser.$('button[tabindex="5"]')).click();
		const checkbox = await browser.$('input[type="checkbox"]');
		await checkbox.waitForExist();
		const initial = await checkbox.isSelected();
		const label = await checkbox.$('..');
		try {
			if (!initial) {
				await label.click();
			}
			await browser.waitUntil(async () => checkbox.isSelected());
			expect(await (await label.$('input + div svg')).isExisting()).to.equal(
				true,
			);
			await label.click();
			await browser.waitUntil(async () => !(await checkbox.isSelected()));
			expect(await (await label.$('input + div svg')).isExisting()).to.equal(
				false,
			);
			await (await browser.$('button=OK')).click();
			await (await browser.$('button[tabindex="5"]')).click();
			expect(
				await (await browser.$('input[type="checkbox"]')).isSelected(),
			).to.equal(false);
			await browser.keys('Tab');
			const reopened = await browser.$('input[type="checkbox"]');
			await browser.execute(() =>
				document
					.querySelector<HTMLInputElement>('input[type="checkbox"]')!
					.focus(),
			);
			expect(
				await browser.execute(
					() =>
						getComputedStyle(
							document.querySelector('input[type="checkbox"] + div')!,
						).outlineStyle,
				),
			).to.equal('solid');
			await browser.keys('Space');
			await browser.waitUntil(async () => reopened.isSelected());
		} finally {
			const current = await browser.$('input[type="checkbox"]');
			if ((await current.isSelected()) !== initial) {
				await (await current.$('..')).click();
				await browser.waitUntil(
					async () => (await current.isSelected()) === initial,
				);
			}
		}
	});
});
