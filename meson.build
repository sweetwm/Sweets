project(
	'sweets',
	'c',
	version: '0.1.0',
	meson_version: '>=1.0',
	default_options: [
		'c_std=c11',
		'warning_level=2',
		'werror=false',
	],
)

cc = meson.get_compiler('c')

add_project_arguments(
	[
		'-DWLR_USE_UNSTABLE',
		'-D_POSIX_C_SOURCE=200809L',
		'-DSWEETS_VERSION="@0@"'.format(meson.project_version()),
	],
	language: 'c',
)

# wl_listener callbacks
add_project_arguments(
	cc.get_supported_arguments('-Wno-unused-parameter'),
	language: 'c',
)

# Keep sanitizer reports symbolized and useful.
if get_option('b_sanitize') != 'none'
	add_project_arguments(
		cc.get_supported_arguments('-fno-omit-frame-pointer'),
		language: 'c',
	)
endif

wlroots = dependency('wlroots-0.20')
wayland_server = dependency('wayland-server')
xkbcommon = dependency('xkbcommon')
lua = dependency('lua5.4')
libinput = dependency('libinput')

sweets_system_config_path = get_option('prefix') / get_option('datadir')
sweets_system_config_path = sweets_system_config_path / 'sweets' / 'sweets.lua'
sweets_system_config_define = '-DSWEETS_SYSTEM_CONFIG_PATH="@0@"'.format(
	sweets_system_config_path,
)
sweets_test_config_define = '-DSWEETS_SYSTEM_CONFIG_PATH="@0@"'.format(
	meson.current_source_dir() / 'config' / 'sweets.lua',
)

# Generate server headers for protocols wlroots implements but doesn't install
wayland_scanner = find_program('wayland-scanner')
protocols = [
	'protocols/wlr-layer-shell-unstable-v1.xml',
	'protocols/wlr-output-power-management-unstable-v1.xml',
]
sweets_protocol_headers = []
foreach xml : protocols
	sweets_protocol_headers += custom_target(
		xml.underscorify() + '_server_h',
		input: xml,
		output: '@BASENAME@-protocol.h',
		command: [wayland_scanner, 'server-header', '@INPUT@', '@OUTPUT@'],
	)
endforeach

sweets_deps = [
	wlroots,
	wayland_server,
	xkbcommon,
	lua,
	libinput,
]

# XWayland is built only when wlroots ships it and the xcb deps are present.
# Lazy, always-on: the Xwayland server spawns on the first X11 client.
xwayland_files = []
wlroots_has_xwayland = wlroots.get_variable(
	'have_xwayland',
	default_value: 'false',
) == 'true'
if wlroots_has_xwayland
	xcb = dependency('xcb', required: false)
	xcb_icccm = dependency('xcb-icccm', required: false)
	xcb_ewmh = dependency('xcb-ewmh', required: false)
	if xcb.found() and xcb_icccm.found() and xcb_ewmh.found()
		sweets_deps += [xcb, xcb_icccm, xcb_ewmh]
		add_project_arguments('-DSWEETS_HAS_XWAYLAND', language: 'c')
			xwayland_files = files(
			'src/shell/xwayland/server.c',
			'src/shell/xwayland/unmanaged.c',
			'src/shell/xwayland/view.c',
			'src/shell/xwayland/surface.c',
			'src/shell/xwayland/requests.c',
			'src/shell/xwayland/view_ops.c',
		)
		message('XWayland support enabled')
	else
		message('XWayland disabled: xcb/xcb-icccm/xcb-ewmh missing')
	endif
else
	message('XWayland disabled: wlroots built without it')
endif

sweets_src_inc = include_directories('src')

executable(
	'sweets',
	files(
		'src/main.c',
		'src/compositor/compositor.c',
		'src/compositor/security_context.c',
		'src/output/output.c',
		'src/output/power.c',
		'src/output/management.c',
		'src/output/gamma.c',
		'src/output/tearing.c',
		'src/input/seat/seat.c',
		'src/input/seat/cursor.c',
		'src/input/seat/drag.c',
		'src/input/seat/gestures.c',
		'src/input/seat/grab.c',
		'src/input/protocols/ime.c',
		'src/input/protocols/ime_popup.c',
		'src/input/keyboard/keyboard.c',
		'src/input/keyboard/keybindings.c',
		'src/input/libinput/config.c',
		'src/input/libinput/runtime.c',
		'src/input/protocols/pointer_constraints.c',
		'src/input/protocols/selection.c',
		'src/input/protocols/shortcuts_inhibit.c',
		'src/input/devices/switch.c',
		'src/input/tablet/tablet.c',
		'src/input/tablet/tablet_pad.c',
		'src/input/tablet/tablet_tool.c',
		'src/input/devices/touch.c',
		'src/input/protocols/virtual_keyboard.c',
		'src/input/protocols/virtual_pointer.c',
		'src/shell/xdg/shell.c',
		'src/shell/xdg/view.c',
		'src/shell/xdg/popup.c',
		'src/shell/view/view.c',
		'src/shell/view/focus.c',
		'src/shell/foreign_toplevel.c',
		'src/shell/rules.c',
		'src/shell/xdg/activation.c',
		'src/shell/xdg/toplevel_icon.c',
		'src/shell/xdg/foreign.c',
		'src/shell/navigation/direction.c',
		'src/shell/navigation/focus.c',
		'src/shell/view/display_mode.c',
		'src/shell/view/minimize.c',
		'src/shell/navigation/move.c',
		'src/shell/view/close.c',
		'src/shell/view/saved_buffer.c',
		'src/shell/view/transaction_engine.c',
		'src/shell/layer_shell.c',
		'src/shell/xdg/decoration.c',
		'src/layout/arrange.c',
		'src/layout/registry.c',
		'src/layout/tile.c',
		'src/layout/monocle.c',
		'src/layout/dwindle.c',
		'src/layout/occlusion.c',
		'src/layout/drop.c',
		'src/layout/tile_resize.c',
		'src/layout/dwindle_resize.c',
		'src/layout/floating.c',
		'src/layout/keyboard_resize.c',
		'src/layout/gaps.c',
		'src/layout/resize.c',
		'src/capture/screencapture.c',
		'src/capture/toplevel_capture.c',
		'src/notify/config_error.c',
		'src/process/spawn.c',
		'src/process/startup.c',
		'src/session/session.c',
		'src/session/idle.c',
		'src/session/lock.c',
		'src/scene/background.c',
		'src/scene/border.c',
		'src/scene/snapshot.c',
		'src/util/list.c',
		'src/workspace/workspace.c',
		'src/workspace/navigation.c',
		'src/workspace/special.c',
		'src/workspace/ext_workspace.c',
		'src/config/loader/loader.c',
		'src/config/model/error.c',
		'src/config/runtime/reload.c',
		'src/config/model/store.c',
		'src/config/model/defaults.c',
		'src/config/schema/sections.c',
		'src/config/schema/input.c',
		'src/config/schema/env.c',
		'src/config/schema/exec.c',
		'src/config/schema/monitor.c',
		'src/config/schema/workspace.c',
		'src/config/parse/binding.c',
		'src/config/schema/rules.c',
		'src/ipc/transport/server.c',
		'src/ipc/events/subscribers.c',
		'src/ipc/events/parse.c',
		'src/ipc/dispatch/command.c',
		'src/ipc/command/input.c',
		'src/ipc/input/match.c',
		'src/ipc/command/output.c',
		'src/ipc/query/query.c',
		'src/ipc/query/input.c',
		'src/ipc/transport/socket_path.c',
		'src/diagnostics/crash.c',
		'src/diagnostics/log.c',
		'src/diagnostics/output_commit.c',
		'src/diagnostics/log_session.c',
		'src/diagnostics/trace.c',
	) + sweets_protocol_headers + xwayland_files,
	include_directories: sweets_src_inc,
	dependencies: sweets_deps,
	c_args: [sweets_system_config_define],
	# Export symbols so crash backtraces resolve to function names.
	export_dynamic: true,
	install: true,
)

install_data(
	'config/sweets.lua',
	install_dir: get_option('datadir') / 'sweets',
)

install_data(
	'packaging/systemd/sweets-session.target',
	install_dir: get_option('prefix') / 'lib' / 'systemd' / 'user',
)
install_data(
	'packaging/xdg-desktop-portal/sweets-portals.conf',
	install_dir: get_option('datadir') / 'xdg-desktop-portal',
)

# CLI client. Dependency-free: talks to the compositor over the IPC socket.
executable(
	'sweetsctl',
	files(
		'src/ipc/client/client.c',
		'src/ipc/transport/socket_path.c',
	),
	include_directories: sweets_src_inc,
	install: true,
)

# Standalone config-error nag bar
wayland_client = dependency('wayland-client')
cairo = dependency('cairo')
pangocairo = dependency('pangocairo')
wayland_protocols = dependency('wayland-protocols')
wl_protocol_dir = wayland_protocols.get_variable('pkgdatadir')

nag_protocols = [
	wl_protocol_dir / 'stable' / 'xdg-shell' / 'xdg-shell.xml',
	'protocols/wlr-layer-shell-unstable-v1.xml',
]
nag_protocol_src = []
foreach xml : nag_protocols
	nag_protocol_src += custom_target(
		xml.underscorify() + '_client_h',
		input: xml,
		output: '@BASENAME@-client-protocol.h',
		command: [wayland_scanner, 'client-header', '@INPUT@', '@OUTPUT@'],
	)
	nag_protocol_src += custom_target(
		xml.underscorify() + '_private_c',
		input: xml,
		output: '@BASENAME@-protocol.c',
		command: [wayland_scanner, 'private-code', '@INPUT@', '@OUTPUT@'],
	)
endforeach

executable(
	'sweets-nag',
	files(
		'src/nag/main.c',
		'src/nag/registry.c',
		'src/nag/surface.c',
		'src/nag/render.c',
	) + nag_protocol_src,
	include_directories: include_directories('src/nag'),
	dependencies: [wayland_client, cairo, pangocairo],
	c_args: ['-D_GNU_SOURCE'], # memfd_create
	install: true,
)

# Unit tests for pure logic. resize.c is self-contained (no compositor state),
# so it links without the rest of the tree; wlroots supplies only headers here.
test_resize = executable(
	'test_resize',
	files(
		'tests/resize_test.c',
		'src/layout/resize.c',
	),
	include_directories: sweets_src_inc,
	dependencies: [wlroots],
)
test('resize_box', test_resize)

# list.c is self-contained intrusive-list logic; links against libwayland only.
test_list = executable(
	'test_list',
	files(
		'tests/list_test.c',
		'src/util/list.c',
	),
	include_directories: sweets_src_inc,
	dependencies: [wayland_server],
)
test('list_swap', test_list)

test_config = executable(
	'test_config',
	files(
		'tests/config_test.c',
		'src/config/loader/loader.c',
		'src/config/model/error.c',
		'src/config/model/store.c',
		'src/config/model/defaults.c',
		'src/config/schema/sections.c',
		'src/config/schema/input.c',
		'src/config/schema/env.c',
		'src/config/schema/exec.c',
		'src/config/schema/monitor.c',
		'src/config/schema/workspace.c',
		'src/config/parse/binding.c',
		'src/config/schema/rules.c',
		'src/layout/registry.c',
	),
	include_directories: sweets_src_inc,
	dependencies: [wlroots, xkbcommon, lua],
	c_args: [sweets_test_config_define],
)
test('config', test_config)

test_config_validation = executable(
	'test_config_validation',
	files(
		'tests/config_validation_test.c',
		'src/config/loader/loader.c',
		'src/config/model/error.c',
		'src/config/model/store.c',
		'src/config/model/defaults.c',
		'src/config/schema/sections.c',
		'src/config/schema/input.c',
		'src/config/schema/env.c',
		'src/config/schema/exec.c',
		'src/config/schema/monitor.c',
		'src/config/schema/workspace.c',
		'src/config/parse/binding.c',
		'src/config/schema/rules.c',
		'src/layout/registry.c',
	),
	include_directories: sweets_src_inc,
	dependencies: [wlroots, xkbcommon, lua],
	c_args: [sweets_test_config_define],
)
test('config_validation', test_config_validation)

test_gaps = executable(
	'test_gaps',
	files(
		'tests/gaps_test.c',
		'src/layout/gaps.c',
	),
	include_directories: sweets_src_inc,
)
test('gaps', test_gaps)

# registry.c is naming/order only, self-contained (no compositor state)
test_layout_registry = executable(
	'test_layout_registry',
	files(
		'tests/layout_registry_test.c',
		'src/layout/registry.c',
	),
	include_directories: sweets_src_inc,
)
test('layout_registry', test_layout_registry)

test_ipc_event = executable(
	'test_ipc_event',
	files(
		'tests/ipc_event_test.c',
		'src/ipc/events/parse.c',
	),
	include_directories: sweets_src_inc,
)
test('ipc_event', test_ipc_event)

test_log_session = executable(
	'test_log_session',
	files(
		'tests/log_session_test.c',
		'src/diagnostics/log_session.c',
	),
	include_directories: sweets_src_inc,
)
test('log_session', test_log_session)

test_output_commit = executable(
	'test_output_commit',
	files(
		'tests/output_commit_test.c',
		'src/diagnostics/output_commit.c',
	),
	include_directories: sweets_src_inc,
)
test('output_commit', test_output_commit)
