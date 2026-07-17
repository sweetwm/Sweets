# Unit tests for pure logic. resize.c is self-contained (no compositor state),
# so it links without the rest of the tree. wlroots supplies only headers here
test_resize = executable(
    'test_resize',
    files(
        '../src/layout/resize/resize.c',
        'layout/resize_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots],
)
test('resize_box', test_resize)

# bezier.c is self-contained easing math, only libm is needed at link time
test_bezier = executable(
    'test_bezier',
    files(
        '../src/anim/bezier.c',
        'anim/bezier_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [cc.find_library('m', required: false)],
)
test('bezier', test_bezier)

test_open_timing = executable(
    'test_open_timing',
    files(
        '../src/anim/view/open_timing.c',
        'anim/open_timing_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [cc.find_library('m', required: false)],
)
test('open_timing', test_open_timing)

# list.c is self-contained intrusive-list logic, links against libwayland only
test_list = executable(
    'test_list',
    files(
        '../src/util/list.c',
        'util/list_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wayland_server],
)
test('list_swap', test_list)

test_number = executable(
    'test_number',
    files(
        '../src/util/number.c',
        'util/number_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [cc.find_library('m', required: false)],
)
test('ipc_numeric', test_number)

test_late_reveal = executable(
    'test_late_reveal',
    files(
        'shell/late_reveal_test.c',
    ),
    include_directories: sweets_src_inc,
)
test('late_reveal', test_late_reveal)

test_transaction_pacing = executable(
    'test_transaction_pacing',
    files(
        '../src/shell/view/transaction_pacing.c',
        'shell/transaction_pacing_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, wayland_server],
)
test('transaction_pacing', test_transaction_pacing)

test_transaction_animation = executable(
    'test_transaction_animation',
    files(
        '../src/shell/view/transaction_animation.c',
        'shell/transaction_animation_test.c',
    ),
    include_directories: sweets_src_inc,
)
test('transaction_animation', test_transaction_animation)

# Everything a config-loading test needs: loader, sandbox, schema, model
config_test_sources = files(
    '../src/config/loader/include.c',
    '../src/config/loader/loader.c',
    '../src/config/loader/sandbox.c',
    '../src/config/model/defaults.c',
    '../src/config/model/destroy.c',
    '../src/config/model/error.c',
    '../src/config/model/monitor_transaction.c',
    '../src/config/model/sources.c',
    '../src/config/model/store.c',
    '../src/config/runtime/environment.c',
    '../src/config/parse/binding.c',
    '../src/config/schema/animations.c',
    '../src/config/schema/appearance.c',
    '../src/config/schema/common.c',
    '../src/config/schema/devices.c',
    '../src/config/schema/env.c',
    '../src/config/schema/exec.c',
    '../src/config/schema/input.c',
    '../src/config/schema/monitor.c',
    '../src/config/schema/rules.c',
    '../src/config/schema/sections.c',
    '../src/config/schema/workspace.c',
    '../src/layout/registry.c',
    '../src/util/number.c',
)

test_config = executable(
    'test_config',
    config_test_sources + files('config/config_test.c'),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, xkbcommon, lua],
    c_args: [sweets_test_config_define],
)
test('config', test_config)

test_config_validation = executable(
    'test_config_validation',
    config_test_sources + files('config/config_validation_test.c'),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, xkbcommon, lua],
    c_args: [sweets_test_config_define],
)
test('config_validation', test_config_validation)

test_config_sandbox = executable(
    'test_config_sandbox',
    config_test_sources + files('config/config_sandbox_test.c'),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, xkbcommon, lua],
    c_args: [sweets_test_config_define],
)
test('config_sandbox', test_config_sandbox)

test_monitor_compare = executable(
    'test_monitor_compare',
    files(
        '../src/config/model/monitor_compare.c',
        'config/monitor_compare_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, xkbcommon],
)
test('monitor_compare', test_monitor_compare)

test_config_include_ownership = executable(
    'test_config_include_ownership',
    files(
        '../src/config/loader/include.c',
        '../src/config/model/destroy.c',
        '../src/config/model/sources.c',
        'config/include_ownership_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, lua],
)
test('config_include_ownership', test_config_include_ownership)

test_gaps = executable(
    'test_gaps',
    files(
        '../src/layout/geometry/gaps.c',
        'layout/gaps_test.c',
    ),
    include_directories: sweets_src_inc,
)
test('gaps', test_gaps)

# columns geometry
test_columns = executable(
    'test_columns',
    files(
        '../src/layout/geometry/columns.c',
        'layout/columns_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots],
)
test('columns', test_columns)

# tabbed geometry
test_tabbed = executable(
    'test_tabbed',
    files(
        '../src/layout/geometry/tabbed.c',
        'layout/tabbed_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots],
)
test('tabbed', test_tabbed)

test_layout_registry = executable(
    'test_layout_registry',
    files(
        '../src/layout/registry.c',
        'layout/registry_test.c',
    ),
    include_directories: sweets_src_inc,
)
test('layout_registry', test_layout_registry)

# slot restore across workspace moves
test_restore = executable(
    'test_restore',
    files(
        '../src/shell/navigation/restore.c',
        'shell/restore_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wayland_server, wlroots],
)
test('restore', test_restore)

test_xdg_interactive = executable(
    'test_xdg_interactive',
    files(
        '../src/shell/xdg/interactive.c',
        'shell/xdg_interactive_test.c',
    )
    + [nag_protocol_src[0], nag_protocol_src[1]],
    include_directories: sweets_src_inc,
    dependencies: [wlroots, wayland_server, wayland_client, dependency('threads')],
)
test('xdg_interactive', test_xdg_interactive)

test_ipc_event = executable(
    'test_ipc_event',
    files(
        '../src/ipc/events/parse.c',
        'ipc/event_test.c',
    ),
    include_directories: sweets_src_inc,
)
test('ipc_event', test_ipc_event)

test_ipc_transport = executable(
    'test_ipc_transport',
    files(
        '../src/ipc/client/io.c',
        '../src/ipc/events/parse.c',
        '../src/ipc/transport/connection.c',
        '../src/util/fd.c',
        'ipc/transport_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wayland_server, wlroots, dependency('threads')],
)
test('ipc_transport', test_ipc_transport)

test_ipc_server = executable(
    'test_ipc_server',
    files(
        '../src/ipc/events/parse.c',
        '../src/ipc/transport/connection.c',
        '../src/ipc/transport/security.c',
        '../src/ipc/transport/server.c',
        '../src/ipc/transport/socket_path.c',
        '../src/util/fd.c',
        'ipc/server_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wayland_server, wlroots],
)
test('ipc_server', test_ipc_server)

test_ipc_security = executable(
    'test_ipc_security',
    files(
        '../src/ipc/transport/security.c',
        'ipc/security_test.c',
    ),
    include_directories: sweets_src_inc,
)
test('ipc_security', test_ipc_security)

test_session_launcher = find_program('packaging/session_test.sh')
test(
    'session_launcher',
    test_session_launcher,
    args: [meson.project_source_root() / 'packaging/sweets-session'],
)

test_session_capabilities = executable(
    'test_session_capabilities',
    files(
        '../src/session/capabilities.c',
        'session/capabilities_test.c',
    ),
    include_directories: sweets_src_inc,
)
test('session_capabilities', test_session_capabilities)

test_process_supervisor = executable(
    'test_process_supervisor',
    files(
        '../src/notify/message.c',
        '../src/process/pipe_writer.c',
        '../src/process/spawn.c',
        '../src/process/supervisor.c',
        '../src/process/supervisor_shutdown.c',
        'process/supervisor_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wayland_server, wlroots],
)
test('process_supervisor', test_process_supervisor, timeout: 10)

test_ipc_json = executable(
    'test_ipc_json',
    files(
        '../src/util/json.c',
        'util/json_test.c',
    ),
    include_directories: sweets_src_inc,
)
test('ipc_json', test_ipc_json)

test_ipc_help = executable(
    'test_ipc_help',
    files(
        '../src/ipc/command/help.c',
        '../src/util/json.c',
        'ipc/help_test.c',
    ),
    include_directories: sweets_src_inc,
)
test('ipc_help', test_ipc_help)

test_log_session = executable(
    'test_log_session',
    files(
        '../src/diagnostics/log_session.c',
        'diagnostics/log_session_test.c',
    ),
    include_directories: sweets_src_inc,
)
test('log_session', test_log_session)

test_crash_handler_helper = executable(
    'test_crash_handler_helper',
    files(
        '../src/diagnostics/crash.c',
        'diagnostics/crash_test.c',
    ),
    include_directories: sweets_src_inc,
    override_options: ['b_sanitize=none'],
)
test_crash_handler = find_program('diagnostics/crash_test.sh')
test(
    'crash_handler',
    test_crash_handler,
    args: [test_crash_handler_helper],
)

test_output_commit = executable(
    'test_output_commit',
    files(
        '../src/diagnostics/output_commit.c',
        'diagnostics/output_commit_test.c',
    ),
    include_directories: sweets_src_inc,
)
test('output_commit', test_output_commit)

test_snapshot = executable(
    'test_snapshot',
    files(
        '../src/scene/snapshot.c',
        '../src/scene/snapshot_transform.c',
        '../src/shell/view/saved_buffer.c',
        'scene/snapshot_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, wayland_server, pixman],
)
test('snapshot_clip', test_snapshot)

test_reveal_geometry = executable(
    'test_reveal_geometry',
    files(
        '../src/anim/reveal_geometry.c',
        'anim/reveal_geometry_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots],
)
test('reveal_geometry', test_reveal_geometry)

test_window_move = executable(
    'test_window_move',
    files(
        '../src/anim/view/move.c',
        '../src/shell/view/surface_clip.c',
        'anim/window_move_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, wayland_server, cc.find_library('m')],
)
test('window_move_commit', test_window_move)

test_mode_cover = executable(
    'test_mode_cover',
    files(
        '../src/anim/layout/cover_geometry.c',
        '../src/anim/layout/cover_snapshot.c',
        '../src/anim/view/mode_cover.c',
        '../src/anim/view/mode_cover_frame.c',
        'anim/mode_cover_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, wayland_server],
)
test('mode_cover', test_mode_cover)

test_layout_morph = executable(
    'test_layout_morph',
    files(
        '../src/anim/layout/cover.c',
        '../src/anim/layout/cover_geometry.c',
        '../src/anim/layout/cover_policy.c',
        '../src/anim/layout/cover_snapshot.c',
        '../src/anim/layout/morph.c',
        'anim/layout_morph_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, wayland_server],
)
test('layout_morph', test_layout_morph)

test_layout_cover = executable(
    'test_layout_cover',
    files(
        '../src/anim/layout/cover.c',
        '../src/anim/layout/cover_geometry.c',
        '../src/anim/layout/cover_policy.c',
        '../src/anim/layout/cover_snapshot.c',
        'anim/layout_cover_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, wayland_server],
)
test('layout_cover', test_layout_cover)

test_layout_cover_deck = executable(
    'test_layout_cover_deck',
    files(
        '../src/anim/layout/cover.c',
        '../src/anim/layout/cover_geometry.c',
        '../src/anim/layout/cover_policy.c',
        '../src/anim/layout/cover_snapshot.c',
        'anim/layout_cover_deck_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, wayland_server],
)
test('layout_cover_deck', test_layout_cover_deck)

test_layout_cover_tile = executable(
    'test_layout_cover_tile',
    files(
        '../src/anim/layout/cover.c',
        '../src/anim/layout/cover_geometry.c',
        '../src/anim/layout/cover_policy.c',
        '../src/anim/layout/cover_snapshot.c',
        'anim/layout_cover_tile_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, wayland_server],
)
test('layout_cover_tile', test_layout_cover_tile)

test_layout_cover_geometry = executable(
    'test_layout_cover_geometry',
    files(
        '../src/anim/layout/cover_geometry.c',
        'anim/layout_cover_geometry_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots],
)
test('layout_cover_geometry', test_layout_cover_geometry)

test_layout_transition = executable(
    'test_layout_transition',
    files(
        '../src/layout/transition.c',
        'layout/transition_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wayland_server, wlroots],
)
test('layout_transition', test_layout_transition)

test_close_focus = executable(
    'test_close_focus',
    files(
        '../src/shell/view/close_focus.c',
        'shell/close_focus_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots],
)
test('close_focus_pointer', test_close_focus)

test_output_mask = executable(
    'test_output_mask',
    files(
        '../src/anim/output_mask.c',
        'anim/output_mask_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, wayland_server],
)
test('animation_output_mask', test_output_mask)

test_output_transaction = executable(
    'test_output_transaction',
    files(
        '../src/output/transaction.c',
        'output/transaction_test.c',
    ),
    include_directories: sweets_src_inc,
)
test('output_transaction', test_output_transaction)

test_output_config_state = executable(
	'test_output_config_state',
	files(
		'../src/output/config_state.c',
		'output/config_state_test.c',
	),
	include_directories: sweets_src_inc,
	dependencies: [wlroots, wayland_server],
)
test('output_config_state', test_output_config_state)

test_session_lock_surface = executable(
    'test_session_lock_surface',
    files(
        '../src/session/lock_surface.c',
        'session/lock_surface_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, wayland_server],
)
test('session_lock_surface', test_session_lock_surface)

test_scene_stack = executable(
    'test_scene_stack',
    files(
        '../src/compositor/scene_stack.c',
        'compositor/scene_stack_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, wayland_server],
    c_args: [
        '-Dwlr_scene_tree_create=sweets_test_scene_tree_create',
        '-Dwlr_scene_node_set_enabled=sweets_test_scene_node_set_enabled',
    ],
)
test('scene_stack_construction', test_scene_stack)

test_border_construction = executable(
    'test_border_construction',
    files(
        '../src/scene/border.c',
        'scene/border_construction_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, wayland_server],
    c_args: [
        '-Dwlr_scene_rect_create=sweets_test_scene_rect_create',
        '-Dwlr_scene_node_destroy=sweets_test_scene_node_destroy',
    ],
)
test('border_construction', test_border_construction)

test_drag_construction = executable(
    'test_drag_construction',
    files(
        '../src/input/seat/drag.c',
        'input/drag_construction_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, wayland_server, cc.find_library('m')],
    c_args: [
        '-Dwlr_scene_tree_create=sweets_test_scene_tree_create',
        '-Dwlr_scene_node_set_enabled=sweets_test_scene_node_set_enabled',
        '-Dwlr_scene_node_destroy=sweets_test_scene_node_destroy',
    ],
)
test('drag_construction', test_drag_construction)

test_seat_lifecycle = executable(
    'test_seat_lifecycle',
    files(
        '../src/input/seat/lifecycle.c',
        'input/seat_lifecycle_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, wayland_server],
    c_args: [
        '-Dwlr_seat_create=sweets_test_wlr_seat_create',
        '-Dwlr_seat_destroy=sweets_test_wlr_seat_destroy',
        '-Dwlr_cursor_shape_manager_v1_create=sweets_test_cursor_shape_create',
    ],
)
test('seat_lifecycle', test_seat_lifecycle)

test_keyboard_lifecycle = executable(
    'test_keyboard_lifecycle',
    files(
        '../src/input/keyboard/lifecycle.c',
        '../src/input/seat/seat.c',
        'input/keyboard_lifecycle_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, wayland_server],
    c_args: [
        '-Dwlr_seat_get_keyboard=sweets_test_get_keyboard',
        '-Dwlr_seat_set_keyboard=sweets_test_set_keyboard',
        '-Dwlr_seat_set_capabilities=sweets_test_set_capabilities',
    ],
)
test('keyboard_lifecycle', test_keyboard_lifecycle)

test_xdg_view_construction = executable(
    'test_xdg_view_construction',
    files(
        '../src/shell/xdg/construction.c',
        'shell/xdg_view_construction_test.c',
    ),
    include_directories: sweets_src_inc,
    dependencies: [wlroots, wayland_server],
    c_args: [
        '-Dwlr_scene_tree_create=sweets_test_scene_tree_create',
        '-Dwlr_scene_xdg_surface_create=sweets_test_scene_xdg_surface_create',
        '-Dwlr_scene_node_set_enabled=sweets_test_scene_node_set_enabled',
        '-Dwlr_scene_node_destroy=sweets_test_scene_node_destroy',
    ],
)
test('xdg_view_construction', test_xdg_view_construction)

if xwayland_files.length() > 0
    test_xwayland_view_construction = executable(
        'test_xwayland_view_construction',
        files(
            '../src/shell/xwayland/view.c',
            'shell/xwayland_view_construction_test.c',
        ),
        include_directories: sweets_src_inc,
        dependencies: [wlroots, wayland_server],
        c_args: [
            '-Dwlr_scene_tree_create=sweets_test_scene_tree_create',
        ],
    )
    test('xwayland_view_construction', test_xwayland_view_construction)
endif

test_nag_safety = executable(
    'test_nag_safety',
    files(
        '../src/nag/input.c',
        '../src/nag/render_limits.c',
        'nag/safety_test.c',
    ),
    include_directories: sweets_src_inc,
)
test('nag_safety', test_nag_safety)

test_output_headless = find_program('output/headless_lifecycle_test.sh')
test(
	'output_headless_lifecycle',
	test_output_headless,
	args: [
		sweets_executable,
		sweetctl_executable,
		meson.project_source_root() / 'config/sweets.lua',
	],
    timeout: 120,
)

test_lifecycle_server = executable(
    'test_lifecycle_server',
    files('integration/headless_server.c'),
    dependencies: sweets_core_dependency,
)

test_lifecycle_xdg_client = executable(
    'test_lifecycle_xdg_client',
    files(
        'integration/buffer.c',
        'integration/client.c',
        'integration/xdg_client.c',
    )
    + [nag_protocol_src[0], nag_protocol_src[1]],
    dependencies: [wayland_client],
)

test_lifecycle_lock_client = executable(
    'test_lifecycle_lock_client',
    files(
        'integration/buffer.c',
        'integration/client.c',
        'integration/lock_client.c',
    )
    + session_lock_client_protocol,
    dependencies: [wayland_client],
)

test_compositor_lifecycle = find_program(
    'integration/compositor_lifecycle_test.sh',
)
foreach animations : ['true', 'false']
    test(
        'compositor_lifecycle_animations_' + animations,
        test_compositor_lifecycle,
        args: [
            test_lifecycle_server,
            sweetctl_executable,
            test_lifecycle_xdg_client,
            test_lifecycle_lock_client,
            meson.project_source_root() / 'config/sweets.lua',
            animations,
        ],
        timeout: 180,
    )
endforeach
