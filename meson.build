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
cairo = dependency('cairo')
pangocairo = dependency('pangocairo')
pixman = dependency('pixman-1')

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
    cairo,
    pangocairo,
    pixman,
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
            'src/shell/xwayland/requests.c',
            'src/shell/xwayland/server.c',
            'src/shell/xwayland/surface.c',
            'src/shell/xwayland/unmanaged.c',
            'src/shell/xwayland/view.c',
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
        'src/action/action.c',
        'src/anim/bezier.c',
        'src/anim/layout_cover.c',
        'src/anim/layout_cover_geometry.c',
        'src/anim/layout_cover_policy.c',
        'src/anim/layout_morph.c',
        'src/anim/output_mask.c',
        'src/anim/reveal_geometry.c',
        'src/anim/window_move.c',
		'src/anim/window_move_mask.c',
        'src/anim/window_open.c',
        'src/anim/workspace_slide.c',
        'src/anim/workspace_slide_clip.c',
        'src/capture/screencapture.c',
        'src/capture/toplevel_capture.c',
        'src/compositor/compositor.c',
        'src/compositor/security_context.c',
        'src/config/loader/include.c',
        'src/config/loader/loader.c',
        'src/config/model/defaults.c',
        'src/config/model/error.c',
        'src/config/model/store.c',
        'src/config/parse/binding.c',
        'src/config/runtime/reload.c',
        'src/config/runtime/watch.c',
        'src/config/runtime/watch_targets.c',
        'src/config/schema/env.c',
        'src/config/schema/exec.c',
        'src/config/schema/input.c',
        'src/config/schema/monitor.c',
        'src/config/schema/rules.c',
        'src/config/schema/sections.c',
        'src/config/schema/workspace.c',
        'src/diagnostics/crash.c',
        'src/diagnostics/log.c',
        'src/diagnostics/log_session.c',
        'src/diagnostics/output_commit.c',
        'src/diagnostics/trace.c',
        'src/input/devices/switch.c',
        'src/input/devices/touch.c',
        'src/input/keyboard/keybindings.c',
        'src/input/keyboard/keyboard.c',
        'src/input/libinput/config.c',
        'src/input/libinput/runtime.c',
        'src/input/protocols/ime.c',
        'src/input/protocols/ime_popup.c',
        'src/input/protocols/pointer_constraints.c',
        'src/input/protocols/selection.c',
        'src/input/protocols/shortcuts_inhibit.c',
        'src/input/protocols/virtual_keyboard.c',
        'src/input/protocols/virtual_pointer.c',
        'src/input/seat/cursor.c',
        'src/input/seat/drag.c',
        'src/input/seat/gestures.c',
        'src/input/seat/grab.c',
        'src/input/seat/seat.c',
        'src/input/tablet/tablet.c',
        'src/input/tablet/tablet_pad.c',
        'src/input/tablet/tablet_tool.c',
        'src/ipc/command/action.c',
        'src/ipc/command/help.c',
        'src/ipc/command/input.c',
        'src/ipc/command/output.c',
        'src/ipc/dispatch/command.c',
        'src/ipc/events/parse.c',
        'src/ipc/events/notify.c',
        'src/ipc/events/subscribers.c',
        'src/ipc/input/match.c',
        'src/ipc/query/input.c',
        'src/ipc/query/json.c',
        'src/ipc/query/json_input.c',
        'src/ipc/query/query.c',
        'src/ipc/transport/server.c',
        'src/ipc/transport/socket_path.c',
        'src/layout/arrange/arrange.c',
        'src/layout/arrange/slots.c',
        'src/layout/geometry/columns.c',
        'src/layout/geometry/gaps.c',
        'src/layout/geometry/tabbed.c',
        'src/layout/placement/drop.c',
        'src/layout/placement/floating.c',
        'src/layout/registry.c',
        'src/layout/resize/centered_master.c',
        'src/layout/resize/columns.c',
        'src/layout/resize/dwindle.c',
        'src/layout/resize/grid.c',
        'src/layout/resize/keyboard.c',
        'src/layout/resize/resize.c',
        'src/layout/resize/tile.c',
        'src/layout/switch.c',
        'src/layout/transition.c',
        'src/layout/group/group.c',
        'src/layout/group/tabs.c',
        'src/layout/tiles/centered_master.c',
        'src/layout/tiles/columns.c',
        'src/layout/tiles/deck.c',
        'src/layout/tiles/dwindle.c',
        'src/layout/tiles/grid.c',
        'src/layout/tiles/monocle.c',
        'src/layout/tiles/tile.c',
        'src/layout/visibility/occlusion.c',
        'src/main.c',
        'src/notify/config_error.c',
        'src/output/gamma.c',
        'src/output/management.c',
        'src/output/output.c',
        'src/output/power.c',
        'src/output/tearing.c',
        'src/process/spawn.c',
        'src/process/startup.c',
        'src/scene/background.c',
        'src/scene/border.c',
        'src/scene/color_management.c',
        'src/scene/snapshot.c',
        'src/scene/tab_strip.c',
        'src/scene/tabbar.c',
        'src/scene/text/cairo_buffer.c',
        'src/scene/text/text_buffer.c',
        'src/session/idle.c',
        'src/session/lock.c',
        'src/session/session.c',
        'src/shell/foreign_toplevel.c',
        'src/shell/layer_shell.c',
        'src/shell/navigation/direction.c',
        'src/shell/navigation/focus.c',
        'src/shell/navigation/move.c',
        'src/shell/navigation/restore.c',
        'src/shell/rules.c',
        'src/shell/view/close.c',
        'src/shell/view/close_focus.c',
        'src/shell/view/display_mode.c',
        'src/shell/view/focus.c',
        'src/shell/view/minimize.c',
        'src/shell/view/saved_buffer.c',
        'src/shell/view/transaction_engine.c',
        'src/shell/view/view.c',
        'src/shell/xdg/activation.c',
        'src/shell/xdg/decoration.c',
        'src/shell/xdg/foreign.c',
        'src/shell/xdg/popup.c',
        'src/shell/xdg/shell.c',
        'src/shell/xdg/toplevel_icon.c',
        'src/shell/xdg/view.c',
        'src/util/json.c',
        'src/util/list.c',
        'src/workspace/ext_workspace.c',
        'src/workspace/navigation.c',
        'src/workspace/special.c',
        'src/workspace/workspace.c',
    )
    + sweets_protocol_headers
    + xwayland_files,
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
    'sweetctl',
    files(
        'src/ipc/client/client.c',
        'src/ipc/transport/socket_path.c',
    ),
    include_directories: sweets_src_inc,
    install: true,
)

# Standalone config-error nag bar
wayland_client = dependency('wayland-client')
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
    'sweetnag',
    files(
        'src/nag/main.c',
        'src/nag/registry.c',
        'src/nag/render.c',
        'src/nag/surface.c',
    )
    + nag_protocol_src,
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
        'src/layout/resize/resize.c',
        'tests/resize_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots],
)
test('resize_box', test_resize)

# bezier.c is self-contained easing math; only libm is needed at link time.
test_bezier = executable(
    'test_bezier',
    files(
        'src/anim/bezier.c',
        'tests/bezier_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [cc.find_library('m', required: false)],
)
test('bezier', test_bezier)

# list.c is self-contained intrusive-list logic; links against libwayland only.
test_list = executable(
    'test_list',
    files(
        'src/util/list.c',
        'tests/list_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wayland_server],
)
test('list_swap', test_list)

test_config = executable(
    'test_config',
    files(
        'src/config/loader/include.c',
        'src/config/loader/loader.c',
        'src/config/model/defaults.c',
        'src/config/model/error.c',
        'src/config/model/store.c',
        'src/config/parse/binding.c',
        'src/config/schema/env.c',
        'src/config/schema/exec.c',
        'src/config/schema/input.c',
        'src/config/schema/monitor.c',
        'src/config/schema/rules.c',
        'src/config/schema/sections.c',
        'src/config/schema/workspace.c',
        'src/layout/registry.c',
        'tests/config_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, xkbcommon, lua],
    c_args: [sweets_test_config_define],
)
test('config', test_config)

test_config_validation = executable(
    'test_config_validation',
    files(
        'src/config/loader/include.c',
        'src/config/loader/loader.c',
        'src/config/model/defaults.c',
        'src/config/model/error.c',
        'src/config/model/store.c',
        'src/config/parse/binding.c',
        'src/config/schema/env.c',
        'src/config/schema/exec.c',
        'src/config/schema/input.c',
        'src/config/schema/monitor.c',
        'src/config/schema/rules.c',
        'src/config/schema/sections.c',
        'src/config/schema/workspace.c',
        'src/layout/registry.c',
        'tests/config_validation_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, xkbcommon, lua],
    c_args: [sweets_test_config_define],
)
test('config_validation', test_config_validation)

test_gaps = executable(
    'test_gaps',
    files(
        'src/layout/geometry/gaps.c',
        'tests/gaps_test.c',
    ),
    include_directories: sweets_src_inc,
)
test('gaps', test_gaps)

# columns geometry
test_columns = executable(
    'test_columns',
    files(
        'src/layout/geometry/columns.c',
        'tests/columns_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots],
)
test('columns', test_columns)

# tabbed geometry
test_tabbed = executable(
    'test_tabbed',
    files(
        'src/layout/geometry/tabbed.c',
        'tests/tabbed_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots],
)
test('tabbed', test_tabbed)

test_layout_registry = executable(
    'test_layout_registry',
    files(
        'src/layout/registry.c',
        'tests/layout_registry_test.c',
    ),
    include_directories: sweets_src_inc,
)
test('layout_registry', test_layout_registry)

# slot restore across workspace moves
test_restore = executable(
    'test_restore',
    files(
        'src/shell/navigation/restore.c',
        'tests/restore_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wayland_server, wlroots],
)
test('restore', test_restore)

test_ipc_event = executable(
    'test_ipc_event',
    files(
        'src/ipc/events/parse.c',
        'tests/ipc_event_test.c',
    ),
    include_directories: sweets_src_inc,
)
test('ipc_event', test_ipc_event)

test_ipc_json = executable(
    'test_ipc_json',
    files(
        'src/util/json.c',
        'tests/ipc_json_test.c',
    ),
    include_directories: sweets_src_inc,
)
test('ipc_json', test_ipc_json)

test_ipc_help = executable(
    'test_ipc_help',
    files(
        'src/ipc/command/help.c',
        'src/util/json.c',
        'tests/ipc_help_test.c',
    ),
    include_directories: sweets_src_inc,
)
test('ipc_help', test_ipc_help)

test_log_session = executable(
    'test_log_session',
    files(
        'src/diagnostics/log_session.c',
        'tests/log_session_test.c',
    ),
    include_directories: sweets_src_inc,
)
test('log_session', test_log_session)

test_output_commit = executable(
    'test_output_commit',
    files(
        'src/diagnostics/output_commit.c',
        'tests/output_commit_test.c',
    ),
    include_directories: sweets_src_inc,
)
test('output_commit', test_output_commit)

test_snapshot = executable(
    'test_snapshot',
    files(
        'src/scene/snapshot.c',
        'src/shell/view/saved_buffer.c',
        'tests/snapshot_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, wayland_server, pixman],
)
test('snapshot_clip', test_snapshot)

test_reveal_geometry = executable(
    'test_reveal_geometry',
    files(
        'src/anim/reveal_geometry.c',
        'tests/reveal_geometry_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots],
)
test('reveal_geometry', test_reveal_geometry)

test_window_move = executable(
    'test_window_move',
    files(
        'src/anim/window_move.c',
        'tests/window_move_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, wayland_server, cc.find_library('m')],
)
test('window_move_commit', test_window_move)

test_layout_morph = executable(
    'test_layout_morph',
    files(
        'src/anim/layout_cover.c',
        'src/anim/layout_cover_geometry.c',
        'src/anim/layout_cover_policy.c',
        'src/anim/layout_morph.c',
        'tests/layout_morph_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, wayland_server],
)
test('layout_morph', test_layout_morph)

test_layout_cover = executable(
    'test_layout_cover',
    files(
        'src/anim/layout_cover.c',
        'src/anim/layout_cover_geometry.c',
        'src/anim/layout_cover_policy.c',
        'tests/layout_cover_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, wayland_server],
)
test('layout_cover', test_layout_cover)

test_layout_cover_deck = executable(
    'test_layout_cover_deck',
    files(
        'src/anim/layout_cover.c',
        'src/anim/layout_cover_geometry.c',
        'src/anim/layout_cover_policy.c',
        'tests/layout_cover_deck_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, wayland_server],
)
test('layout_cover_deck', test_layout_cover_deck)

test_layout_cover_tile = executable(
    'test_layout_cover_tile',
    files(
        'src/anim/layout_cover.c',
        'src/anim/layout_cover_geometry.c',
        'src/anim/layout_cover_policy.c',
        'tests/layout_cover_tile_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, wayland_server],
)
test('layout_cover_tile', test_layout_cover_tile)

test_layout_cover_geometry = executable(
    'test_layout_cover_geometry',
    files(
        'src/anim/layout_cover_geometry.c',
        'tests/layout_cover_geometry_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots],
)
test('layout_cover_geometry', test_layout_cover_geometry)

test_layout_transition = executable(
    'test_layout_transition',
    files(
        'src/layout/transition.c',
        'tests/layout_transition_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wayland_server, wlroots],
)
test('layout_transition', test_layout_transition)

test_close_focus = executable(
    'test_close_focus',
    files(
        'src/shell/view/close_focus.c',
        'tests/close_focus_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots],
)
test('close_focus_pointer', test_close_focus)

test_output_mask = executable(
    'test_output_mask',
    files(
        'src/anim/output_mask.c',
        'tests/output_mask_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, wayland_server],
)
test('animation_output_mask', test_output_mask)
