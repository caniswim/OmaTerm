#include "background-effect.h"
#include "drop.h"
#include "presentation.h"
#include <SDL3/SDL.h>
#include <stdint.h>
#include <string.h>
#include <time.h>
#include <wayland-client.h>

static uint32_t wake_event;
static struct wl_callback *frame_callback;
static struct wp_presentation *presentation;

static void registry_global(void *user, struct wl_registry *registry,
                            uint32_t name, const char *interface,
                            uint32_t version) {
  (void)user;
  (void)version;
  if (!strcmp(interface, "wp_presentation") && !presentation)
    presentation =
        wl_registry_bind(registry, name, &wp_presentation_interface, 1);
}
static void removed(void *user, struct wl_registry *registry, uint32_t name) {
  (void)user;
  (void)registry;
  (void)name;
}
static const struct wl_registry_listener registry_listener = {registry_global,
                                                              removed};
static clockid_t present_clock = (clockid_t)-1;
uint64_t mt_clock_ns(void) {
  struct timespec ts;
  if (clock_gettime(present_clock, &ts) != 0)
    return 0;
  return (uint64_t)ts.tv_sec * 1000000000ull + ts.tv_nsec;
}
static void clock_id(void *user, struct wp_presentation *p, uint32_t id) {
  (void)user;
  (void)p;
  present_clock = (clockid_t)id;
}
static const struct wp_presentation_listener presentation_listener = {clock_id};

extern void mt_presented(uint64_t serial, uint64_t time_ns,
                         uint32_t refresh_ns);
static void sync_output(void *data, struct wp_presentation_feedback *fb,
                        struct wl_output *output) {
  (void)data;
  (void)fb;
  (void)output;
}
static void presented(void *data, struct wp_presentation_feedback *fb,
                      uint32_t hi, uint32_t lo, uint32_t ns, uint32_t refresh,
                      uint32_t seq_hi, uint32_t seq_lo, uint32_t flags) {
  (void)seq_hi;
  (void)seq_lo;
  (void)flags;
  mt_presented((uintptr_t)data,
               (((uint64_t)hi << 32) | lo) * UINT64_C(1000000000) + ns,
               refresh);
  wp_presentation_feedback_destroy(fb);
}
static void discarded(void *data, struct wp_presentation_feedback *fb) {
  mt_presented((uintptr_t)data, 0, 0);
  wp_presentation_feedback_destroy(fb);
}
static const struct wp_presentation_feedback_listener feedback_listener = {
    sync_output, presented, discarded};

SDL_Window *mt_open(bool transparent, const char *app_id, const char *title) {
  SDL_SetHint(SDL_HINT_VIDEO_DRIVER, "wayland");
  SDL_SetHint(SDL_HINT_APP_ID, app_id);
  SDL_SetAppMetadata("OmaTerm", "0.1", "omaterm");
  if (!mt_drop_open() || !SDL_Init(SDL_INIT_VIDEO)) {
    mt_drop_close();
    return NULL;
  }
  SDL_SetEventEnabled(SDL_EVENT_DROP_FILE, false);
  SDL_SetEventEnabled(SDL_EVENT_DROP_TEXT, false);
  wake_event = SDL_RegisterEvents(2);
  SDL_Window *w =
      SDL_CreateWindow(title, 920, 550,
                       SDL_WINDOW_VULKAN | SDL_WINDOW_HIGH_PIXEL_DENSITY |
                           SDL_WINDOW_BORDERLESS | SDL_WINDOW_RESIZABLE |
                           (transparent ? SDL_WINDOW_TRANSPARENT : 0));
  if (w) {
    mt_drop_target(w);
    SDL_StartTextInput(w);
  }
  if (!w) {
    SDL_Quit();
    mt_drop_close();
  }
  return w;
}
bool mt_fullscreen(SDL_Window *window) {
  return (SDL_GetWindowFlags(window) & SDL_WINDOW_FULLSCREEN) != 0;
}
void mt_wake(void) {
  SDL_Event event = {0};
  event.type = wake_event;
  SDL_PushEvent(&event);
}
void mt_theme_wake(void) {
  SDL_Event event = {0};
  event.type = wake_event + 1;
  SDL_PushEvent(&event);
}
void *mt_native(SDL_Window *window, int display) {
  return SDL_GetPointerProperty(SDL_GetWindowProperties(window),
                                display
                                    ? SDL_PROP_WINDOW_WAYLAND_DISPLAY_POINTER
                                    : SDL_PROP_WINDOW_WAYLAND_SURFACE_POINTER,
                                NULL);
}
// Only a translucent window with blur enabled needs these protocol objects.
static struct ext_background_effect_manager_v1 *effects;
static struct ext_background_effect_surface_v1 *effect_surface;
static struct wl_compositor *compositor;
static bool blur_capable;

static void
effect_capabilities(void *user,
                    struct ext_background_effect_manager_v1 *manager,
                    uint32_t flags) {
  (void)user;
  (void)manager;
  blur_capable =
      (flags & EXT_BACKGROUND_EFFECT_MANAGER_V1_CAPABILITY_BLUR) != 0;
}
static const struct ext_background_effect_manager_v1_listener effect_listener =
    {effect_capabilities};

static void discover_effect(void *user, struct wl_registry *registry,
                            uint32_t name, const char *interface,
                            uint32_t version) {
  (void)user;
  (void)version;
  if (!strcmp(interface, ext_background_effect_manager_v1_interface.name) &&
      !effects) {
    effects = wl_registry_bind(registry, name,
                               &ext_background_effect_manager_v1_interface, 1);
    ext_background_effect_manager_v1_add_listener(effects, &effect_listener,
                                                  NULL);
  } else if (!strcmp(interface, wl_compositor_interface.name) && !compositor) {
    compositor = wl_registry_bind(registry, name, &wl_compositor_interface, 1);
  }
}
static const struct wl_registry_listener effect_registry_listener = {
    discover_effect, removed};

static void release_blur(void) {
  if (effect_surface)
    ext_background_effect_surface_v1_destroy(effect_surface);
  if (effects)
    ext_background_effect_manager_v1_destroy(effects);
  if (compositor)
    wl_compositor_destroy(compositor);
  effect_surface = NULL;
  effects = NULL;
  compositor = NULL;
  blur_capable = false;
}

bool mt_set_blur(SDL_Window *window, bool enabled) {
  if (!enabled) {
    release_blur();
    return true;
  }
  if (effect_surface)
    return blur_capable;
  if (!(SDL_GetWindowFlags(window) & SDL_WINDOW_TRANSPARENT))
    return false;
  struct wl_display *display = mt_native(window, 1);
  struct wl_registry *registry = wl_display_get_registry(display);
  wl_registry_add_listener(registry, &effect_registry_listener, NULL);
  int result = wl_display_roundtrip(display);
  wl_registry_destroy(registry);
  if (result < 0 || !effects || !compositor ||
      wl_display_roundtrip(display) < 0) {
    release_blur();
    return false;
  }
  // Compositors clip the region to the surface, including after a resize.
  // The request stays in effect if the compositor temporarily disables blur.
  struct wl_region *region = wl_compositor_create_region(compositor);
  wl_region_add(region, 0, 0, INT32_MAX, INT32_MAX);
  effect_surface = ext_background_effect_manager_v1_get_background_effect(
      effects, mt_native(window, 0));
  ext_background_effect_surface_v1_set_blur_region(effect_surface, region);
  wl_region_destroy(region);
  return blur_capable;
}
static void frame_done(void *unused, struct wl_callback *cb, uint32_t time_ms) {
  (void)unused;
  (void)time_ms;
  wl_callback_destroy(cb);
  frame_callback = NULL;
  mt_wake();
}
static const struct wl_callback_listener frame_listener = {frame_done};
int mt_frame_pending(void) { return frame_callback != NULL; }
void mt_request_frame(SDL_Window *window) {
  if (frame_callback)
    return;
  frame_callback = wl_surface_frame(mt_native(window, 0));
  wl_callback_add_listener(frame_callback, &frame_listener, NULL);
}
int mt_measure_start(SDL_Window *window) {
  struct wl_display *display = mt_native(window, 1);
  struct wl_registry *registry = wl_display_get_registry(display);
  wl_registry_add_listener(registry, &registry_listener, NULL);
  wl_display_roundtrip(display);
  wl_registry_destroy(registry);
  if (!presentation)
    return 0;
  wp_presentation_add_listener(presentation, &presentation_listener, NULL);
  return wl_display_roundtrip(display) >= 0 && present_clock != (clockid_t)-1;
}
void mt_measure_frame(SDL_Window *window, uint64_t serial) {
  if (!presentation)
    return;
  struct wp_presentation_feedback *fb =
      wp_presentation_feedback(presentation, mt_native(window, 0));
  wp_presentation_feedback_add_listener(fb, &feedback_listener,
                                        (void *)(uintptr_t)serial);
}
void mt_close(SDL_Window *window) {
  release_blur();
  if (frame_callback)
    wl_callback_destroy(frame_callback);
  frame_callback = NULL;
  if (presentation)
    wp_presentation_destroy(presentation);
  presentation = NULL;
  SDL_DestroyWindow(window);
  SDL_Quit();
  mt_drop_close();
}

// Pointers in an event are consumed in Rust before polling SDL again.
struct mt_event {
  int kind, a, b;
  float x, y;
  uint32_t scan, shifted;
  const char *text;
};
int mt_event_next(struct mt_event *out, int timeout_ms) {
  *out = (struct mt_event){0};
  if (mt_drop_pending()) {
    out->kind = mt_drop_read(&out->text, &out->a, timeout_ms);
    return out->kind != 0;
  }
  SDL_Event e;
  bool received =
      timeout_ms ? SDL_WaitEventTimeout(&e, timeout_ms) : SDL_PollEvent(&e);
  if (!received)
    return 0;
  *out = (struct mt_event){0};
  SDL_Keymod mods;
  switch (e.type) {
  case SDL_EVENT_QUIT:
  case SDL_EVENT_WINDOW_CLOSE_REQUESTED:
    out->kind = 1;
    break;
  case SDL_EVENT_WINDOW_ENTER_FULLSCREEN:
  case SDL_EVENT_WINDOW_LEAVE_FULLSCREEN:
  case SDL_EVENT_WINDOW_PIXEL_SIZE_CHANGED:
  case SDL_EVENT_WINDOW_DISPLAY_SCALE_CHANGED:
    out->kind = 2;
    break;
  case SDL_EVENT_WINDOW_EXPOSED:
    out->kind = 3;
    break;
  case SDL_EVENT_TEXT_INPUT:
    out->kind = 4;
    out->text = e.text.text;
    break;
  case SDL_EVENT_KEY_DOWN:
    out->kind = 5;
    mods = e.key.mod;
    out->a = e.key.key;
    out->scan = e.key.scancode;
    out->shifted = SDL_GetKeyFromScancode(
        e.key.scancode, mods & (SDL_KMOD_SHIFT | SDL_KMOD_CAPS), false);
    out->b = (!!(mods & SDL_KMOD_SHIFT)) | ((!!(mods & SDL_KMOD_ALT)) << 1) |
             ((!!(mods & SDL_KMOD_CTRL)) << 2) |
             ((!!(mods & SDL_KMOD_GUI)) << 3) |
             ((!!(mods & SDL_KMOD_MODE)) << 4);
    break;
  case SDL_EVENT_WINDOW_FOCUS_GAINED:
  case SDL_EVENT_WINDOW_FOCUS_LOST:
    out->kind = 7;
    out->a = e.type == SDL_EVENT_WINDOW_FOCUS_GAINED;
    break;
  case SDL_EVENT_MOUSE_WHEEL:
    out->kind = 6;
    out->a = e.wheel.integer_y *
             (e.wheel.direction == SDL_MOUSEWHEEL_FLIPPED ? -1 : 1);
    out->x = e.wheel.mouse_x;
    out->y = e.wheel.mouse_y;
    break;
  case SDL_EVENT_MOUSE_BUTTON_DOWN:
  case SDL_EVENT_MOUSE_BUTTON_UP:
    out->kind = e.type == SDL_EVENT_MOUSE_BUTTON_DOWN ? 8 : 9;
    out->a = e.button.button;
    out->x = e.button.x;
    out->y = e.button.y;
    break;
  case SDL_EVENT_MOUSE_MOTION:
    out->kind = 10;
    out->x = e.motion.x;
    out->y = e.motion.y;
    break;
  default:
    if (e.type == wake_event + 1)
      out->kind = 11;
    break;
  }
  if (out->kind == 6 || (out->kind >= 8 && out->kind <= 10)) {
    SDL_Window *window = SDL_GetWindowFromEvent(&e);
    float density = window ? SDL_GetWindowPixelDensity(window) : 1.0f;
    out->x *= density;
    out->y *= density;
    mods = SDL_GetModState();
    out->b = (!!(mods & SDL_KMOD_SHIFT)) | ((!!(mods & SDL_KMOD_ALT)) << 1) |
             ((!!(mods & SDL_KMOD_CTRL)) << 2);
  }
  return 1;
}
