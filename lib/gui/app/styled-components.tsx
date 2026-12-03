/*
 * Copyright 2018 balena.io
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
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

import * as React from 'react';
import type {
	FlexProps,
	ButtonProps,
	TableProps as BaseTableProps,
} from 'rendition';
import {
	Alert as AlertBase,
	Flex,
	Button,
	Link as LinkBase,
	Modal as ModalBase,
	Provider,
	Table as BaseTable,
	Txt,
} from 'rendition';
import styled, { createGlobalStyle, css } from 'styled-components';

import { colors, theme } from './theme';

/**
 * @summary Standard modal submit and cancel buttons (see withModalPrimaryButton
 * and withModalCancelButton). Global because modals render in a portal.
 */
const ModalButtonStyles = createGlobalStyle`
	.etcher-modal-submit.etcher-modal-submit.etcher-modal-submit,
	.etcher-modal-cancel.etcher-modal-cancel.etcher-modal-cancel {
		font-size: 14px;
		font-weight: 600;
		box-shadow: none;
		opacity: 1;
	}

	.etcher-modal-submit.etcher-modal-submit.etcher-modal-submit {
		background: ${colors.background};
		border: 1px solid ${colors.background};
		color: ${colors.warmWhite};

		svg {
			color: ${colors.warmWhite} !important;
		}

		&:enabled:hover,
		&:enabled:active,
		&:enabled:focus-visible {
			background: ${colors.backgroundHover};
			border-color: ${colors.backgroundHover};
			color: ${colors.warmWhite};
		}

		/* The global disabled style (transparent, light text) suits the dark
		   main page but hides the button on a light modal */
		&:disabled {
			background: ${colors.background};
			color: ${colors.warmWhite};
			opacity: 0.35;
		}
	}

	.etcher-modal-cancel.etcher-modal-cancel.etcher-modal-cancel {
		background: none;
		border: 1px solid #27212a80;
		color: ${colors.foreground.inverse};

		&:enabled:hover,
		&:enabled:active,
		&:enabled:focus-visible {
			background: none;
			border-color: ${colors.foreground.inverse};
			color: ${colors.foreground.inverse};
		}
	}
`;

export const ThemedProvider = ({ children, ...props }: any) => (
	<Provider theme={theme} {...props}>
		<ModalButtonStyles />
		{children}
	</Provider>
);

export const BaseButton = styled(Button)`
	font-size: 16px;
	border-radius: 0;

	${(props: ButtonProps) =>
		props.primary
			? `
		&&& {
			font-size: 14px;
		}

		&&&:enabled,
		&&&:enabled:focus {
			background: ${colors.primary.background};
			color: ${colors.foreground.inverse};
			font-weight: 600;

			svg {
				color: ${colors.foreground.inverse} !important;
			}
		}

		&&&:enabled:hover,
		&&&:enabled:active {
			background: ${colors.primary.hover};
			color: ${colors.foreground.inverse};
			font-weight: 600;

			svg {
				color: ${colors.foreground.inverse} !important;
			}
		}
	`
			: ''}

	&&&:disabled {
		background-color: ${colors.dark.disabled.background};
		color: ${colors.dark.disabled.foreground};

		svg {
			color: ${colors.dark.disabled.foreground} !important;
		}
	}
`;

/**
 * @summary Plain step-style button: subtle text at rest, primary background
 * with inverse text on hover
 */
export const subtleButtonStyles = css`
	color: ${colors.foreground.subtle};

	:enabled:hover {
		background-color: ${colors.primary.hover};
		color: ${colors.foreground.inverse};
		font-weight: 600;

		svg {
			color: ${colors.foreground.inverse} !important;
		}
	}
`;

/**
 * @summary Link in the "link" colour. Rendition defaults links to the
 * primary colour.
 */
export const Link = styled((props) => (
	<LinkBase color={colors.foreground.link} {...props} />
))`
	&&:hover,
	&&:active {
		color: ${colors.foreground.linkHover};
	}
`;

export const IconButton = styled((props) => <Button plain {...props} />)`
	&&& {
		width: 24px;
		min-width: 0;
		height: 24px;
		padding: 0;
		font-size: 24px;
		color: ${colors.foreground.subtle};

		> svg {
			font-size: 1em;
		}
	}
`;

export const StepButton = styled((props: ButtonProps) => (
	<BaseButton {...props}></BaseButton>
))`
	font-size: 14px;
`;

export const ChangeButton = styled(Button)`
	&& {
		/* Link-like text button: body font, not the button font */
		font-family: ${theme.font};
		border-radius: 0;
		color: ${colors.foreground.link};
		padding: 0;
		width: auto;
		min-width: 0;
		height: 18px;
		font-size: 14px;
		font-weight: 600;

		&:enabled {
			&:hover,
			&:focus-visible,
			&:active {
				color: ${colors.foreground.linkHover};
			}
		}
	}
`;

/**
 * @summary Text button that isn't link-like (e.g. the shortened image name):
 * button font (from the theme), subtle text, warm white on hover
 */
export const textButtonStyles = css`
	/* No button sizing (min width, vertical padding) for text buttons */
	&&& {
		min-width: 0;
		padding-top: 0;
		padding-bottom: 0;
		font-weight: 400;
		font-size: 14px;
		color: ${colors.foreground.subtle};
	}

	&&&:enabled:hover,
	&&&:enabled:focus-visible,
	&&&:enabled:active {
		color: ${colors.warmWhite};
	}
`;

export const StepNameButton = styled(BaseButton)`
	${textButtonStyles}

	display: inline-flex;
	justify-content: center;
	align-items: center;
	width: 100%;

	&&& {
		height: 48px;
	}
`;

export const Footer = styled(Txt)`
	margin-top: 10px;
	color: ${colors.dark.disabled.foreground};
	font-size: 10px;
`;

export const DetailsText = (props: FlexProps) => (
	<Flex alignItems="center" color={colors.foreground.subtlest} {...props} />
);

const modalFooterShadowCss = css`
	overflow: auto;
	background:
		0,
		linear-gradient(rgba(255, 255, 255, 0), white 70%) 0 100%,
		0,
		linear-gradient(rgba(255, 255, 255, 0), rgba(221, 225, 240, 0.5) 70%) 0 100%;
	background-repeat: no-repeat;
	background-size:
		100% 40px,
		100% 40px,
		100% 8px,
		100% 8px;

	background-repeat: no-repeat;
	background-color: white;
	background-size:
		100% 40px,
		100% 40px,
		100% 8px,
		100% 8px;
	background-attachment: local, local, scroll, scroll;
`;

/**
 * @summary Strip anything that would change a modal button's colour variant,
 * so every modal uses the standard submit and cancel styles
 */
const withoutButtonVariant = ({
	warning,
	danger,
	outline,
	primary,
	secondary,
	tertiary,
	quartenary,
	info,
	success,
	plain,
	light,
	bg,
	color,
	...rest
}: ButtonProps = {}): ButtonProps => rest;

/**
 * @summary Standard modal submit button (styled by ModalButtonStyles)
 */
const withModalPrimaryButton = (buttonProps?: ButtonProps): ButtonProps => {
	const rest = withoutButtonVariant(buttonProps);
	return {
		...rest,
		className: `${rest.className ?? ''} etcher-modal-submit`.trim(),
	};
};

/**
 * @summary Standard modal cancel button (styled by ModalButtonStyles)
 */
const withModalCancelButton = (buttonProps?: ButtonProps): ButtonProps => {
	const rest = withoutButtonVariant(buttonProps);
	return {
		...rest,
		className: `${rest.className ?? ''} etcher-modal-cancel`.trim(),
	};
};

export const SmallModal = ({
	primaryButtonProps,
	cancelButtonProps,
	...props
}: any) => (
	<ModalBase
		primaryButtonProps={withModalPrimaryButton(primaryButtonProps)}
		cancelButtonProps={withModalCancelButton(cancelButtonProps)}
		{...props}
	/>
);

export const Modal = styled(
	({ style, children, primaryButtonProps, cancelButtonProps, ...props }) => {
		return (
			<ModalBase
				primaryButtonProps={withModalPrimaryButton(primaryButtonProps)}
				position="top"
				width="97vw"
				cancelButtonProps={withModalCancelButton({
					...cancelButtonProps,
					style: { marginRight: '20px', ...cancelButtonProps?.style },
				})}
				style={{
					height: '87.5vh',
					...style,
				}}
				{...props}
			>
				<ScrollableFlex flexDirection="column" width="100%" height="90%">
					{children.length ? children.map((c: any) => <>{c}</>) : children}
				</ScrollableFlex>
			</ModalBase>
		);
	},
)`
	> div {
		padding: 0;
		height: 99%;

		> div:first-child {
			height: 81%;
			padding: 24px 30px 0;
		}

		> h3 {
			margin: 0;
			padding: 24px 30px 0;
			height: 14.3%;
		}

		> div:first-child {
			height: 81%;
			padding: 24px 30px 0;
		}

		> div:nth-child(2) {
			height: 61%;
			padding: 0 30px;
			${modalFooterShadowCss}
		}

		> div:last-child {
			margin: 0;
			flex-direction: row;
			border-radius: 0 0 7px 7px;
			height: 80px;
			background-color: #fff;
			justify-content: center;
			width: 100%;
		}

		::-webkit-scrollbar {
			display: none;
		}
	}
`;

export const ScrollableFlex = styled(Flex)`
	overflow: auto;

	::-webkit-scrollbar {
		display: none;
	}

	> div > div {
		/* This is required for the sticky table header in TargetsTable */
		overflow-x: visible;
	}
`;

export const Alert = styled((props) => (
	<AlertBase warning emphasized {...props}></AlertBase>
))`
	position: fixed;
	top: -40px;
	left: 50%;
	transform: translate(-50%, 0px);
	height: 30px;
	min-width: 50%;
	padding: 0px;
	justify-content: center;
	align-items: center;
	font-size: 14px;
	background-color: #fca321;
	text-align: center;

	* {
		color: #ffffff;
	}

	> div:first-child {
		display: none;
	}
`;

export interface GenericTableProps<T> extends BaseTableProps<T> {
	refFn: (t: BaseTable<T>) => void;
	data: T[];
	checkedRowsNumber?: number;
	multipleSelection: boolean;
	showWarnings?: boolean;
}

function GenericTable<T>(
	props: GenericTableProps<T>,
): React.ReactElement<GenericTableProps<T>> {
	return (
		<div>
			<BaseTable<T> ref={props.refFn} {...props} />
		</div>
	);
}

function StyledTable<T>() {
	return styled((props: GenericTableProps<T>) => (
		<GenericTable<T> {...props} />
	))`
		[data-display='table-head']
			> [data-display='table-row']
			> [data-display='table-cell'] {
			position: sticky;
			background-color: #f8f9fd;
			top: 0;
			z-index: 1;

			input[type='checkbox'] + div {
				display: ${(props) => (props.multipleSelection ? 'flex' : 'none')};

				${(props) =>
					props.multipleSelection &&
					props.checkedRowsNumber !== 0 &&
					props.checkedRowsNumber !== props.data.length
						? `
						font-weight: 600;
						color: ${colors.foreground.inverse};
						background: #ffffff;

						::after {
							content: '–';
						}
						`
						: ''}
				}
			}
		}

		[data-display='table-head'] > [data-display='table-row'],
		[data-display='table-body'] > [data-display='table-row'] {
			> [data-display='table-cell']:first-child {
				padding-left: 15px;
			}

			> [data-display='table-cell']:last-child {
				padding-right: 0;
			}
		}

		[data-display='table-body'] > [data-display='table-row'] {
			&:nth-of-type(2n) {
				background: transparent;
			}

			&[data-highlight='true'] {
				&.system {
					background-color: ${(props) => (props.showWarnings ? '#fff5e6' : '#e8f5fc')};
				}

				> [data-display='table-cell']:first-child {
					box-shadow: none;
				}
			}
		}

		&& [data-display='table-row'] > [data-display='table-cell'] {
			padding: 6px 8px;
			color: #2a506f;
		}

		input[type='checkbox'] + div {
			border-radius: ${(props) => (props.multipleSelection ? '4px' : '50%')};
		}
	`;
}

export const Table = <T extends object>(props: GenericTableProps<T>) => {
	const TypedStyledFunctional = StyledTable<T>();
	return <TypedStyledFunctional {...props} />;
};
