#include <libweston/libweston.h>
#include <weston.h>

static void center_pointer(void *data)
{
    struct weston_compositor *compositor = data;
    struct weston_seat *seat;
    wl_list_for_each(seat, &compositor->seat_list, link) {
        struct weston_pointer *pointer = weston_seat_get_pointer(seat);
        if (pointer) {
            weston_pointer_move_to(pointer, (struct weston_coord_global){.c = {720, 450}});
            weston_pointer_send_frame(pointer);
        }
    }
}

WL_EXPORT int wet_module_init(struct weston_compositor *compositor, int *argc, char *argv[])
{
    struct wl_event_loop *loop = wl_display_get_event_loop(compositor->wl_display);
    return wl_event_loop_add_idle(loop, center_pointer, compositor) ? 0 : -1;
}
