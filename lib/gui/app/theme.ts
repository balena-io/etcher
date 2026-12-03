/*
 * Copyright 2018 balena.io
 *
 * Licensed under the Apache License, Version 2.0 (the "License"),
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *    http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

import * as _ from 'lodash';
import { Theme } from 'rendition';

export const colors = {
	warmWhite: '#FBF4EE',
	background: '#27212A',
	// Hover for buttons and controls filled with `background`
	backgroundHover: '#564D5A',
	accent: {
		secondary: '#FFCBE3',
	},
	foreground: {
		subtle: '#FBF4EEE5',
		inverse: '#27212A',
		subtlest: '#FBF4EE80',
		link: '#06AEEF',
		linkHover: '#82D2F2',
	},
	dark: {
		foreground: '#fff',
		background: '#4d5057',
		soft: {
			foreground: '#ddd',
			background: '#64686a',
		},
		disabled: {
			foreground: '#FBF4EE59',
			background: 'transparent',
		},
	},
	light: {
		foreground: '#666',
		background: '#fff',
		soft: {
			foreground: '#b3b3b3',
		},
		disabled: {
			foreground: '#787c7f',
			background: '#d5d5d5',
		},
	},
	default: {
		foreground: '#b3b3b3',
		background: '#ececec',
	},
	primary: {
		foreground: '#27212A',
		background: '#FFFFBC',
		hover: '#F2E376',
		// Fallback for rendition's blue primary palette: `main` is the base of
		// primary buttons and checkboxes, `dark` their hover. Our own rules
		// override both, but anything that falls back would otherwise be blue.
		main: '#FFFFBC',
		dark: '#FFFFBC',
	},
	// Default dark text used by rendition (modal text, outline/Cancel buttons,
	// empty-list labels). Rendition's own default is the old blue #2A506F.
	text: {
		main: '#27212A',
	},
	secondary: {
		foreground: '#000',
		background: '#ddd',
		main: '#fff',
	},
	warning: {
		foreground: '#fff',
		background: '#fca321',
	},
	danger: {
		foreground: '#fff',
		background: '#d9534f',
	},
	success: {
		foreground: '#fff',
		background: '#5fb835',
	},
};

const font = "'Funnel Sans', sans-serif";
// Buttons use Funnel Display, except text buttons (see styled-components.tsx)
export const buttonFont = "'Funnel Display', sans-serif";

export const theme = _.merge({}, Theme, {
	colors,
	font,
	header: {
		height: '40px',
	},
	global: {
		font: {
			family: font,
			size: 16,
		},
		text: {
			medium: {
				size: 16,
			},
		},
	},
	button: {
		border: {
			width: '0',
			radius: '0',
		},
		disabled: {
			opacity: 1,
		},
		// Sizing for buttons that don't look like text or links. Text-like and
		// link-like buttons reset it (see styled-components.tsx).
		extend: () => `
			font-size: 16px;
			font-family: ${buttonFont};

			&& {
				width: auto;
				min-width: 199px;
				height: auto;
				padding-top: 15px;
				padding-bottom: 15px;
			}

			:disabled {
				background-color: ${colors.dark.disabled.background};
				color: ${colors.dark.disabled.foreground};
				opacity: 1;

				:hover {
					background-color: ${colors.dark.disabled.background};
					color: ${colors.dark.disabled.foreground};
				}
			}
		`,
	},
	checkBox: {
		// Toggle knob (checked and unchecked). Rendition computes these from
		// its own blue primary, so they must be set here explicitly.
		color: colors.background,
		toggle: {
			color: {
				dark: colors.background,
				light: colors.background,
			},
		},
	},
	layer: {
		extend: () => `
			> div:first-child {
				background-color: transparent;
			}
		`,
	},
});
