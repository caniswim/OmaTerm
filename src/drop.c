// Receive unmodified MIME data. SDL's file events discard remote URIs and
// its text events tokenize on newlines, losing empty lines and delimiters.
#define _GNU_SOURCE
#include "drop.h"
#include <errno.h>
#include <fcntl.h>
#include <glib.h>
#include <poll.h>
#include <string.h>
#include <unistd.h>

extern void mt_wake(void);
enum { DROP_TEXT = 12, DROP_URIS, CLIPBOARD_TEXT };
struct offer {
  struct wl_data_offer *proxy;
  const char *text;
  bool uris;
  int drag_fd;
  uint32_t action;
};
struct seat {
  uint32_t name;
  struct wl_seat *proxy;
  struct wl_data_device *device;
  struct offer *drag, *selection;
};
struct transfer {
  int fd, kind;
  Uint64 last_read;
  struct offer *drop;
  GByteArray *bytes;
};
static struct wl_display *display;
static struct wl_registry *registry;
static struct wl_data_device_manager *manager;
static struct wl_surface *target;
static GList *seats;
static GQueue transfers;
static GByteArray *delivered;

static void dispose(struct offer *offer) {
  if (offer) {
    if (offer->drag_fd >= 0)
      close(offer->drag_fd);
    wl_data_offer_destroy(offer->proxy);
    g_free(offer);
  }
}
static void mime(void *data, struct wl_data_offer *proxy, const char *type) {
  (void)proxy;

  struct offer *offer = data;
  static const char *const formats[] = {"text/plain;charset=utf-8",
                                        "UTF8_STRING", "text/plain", "TEXT",
                                        "STRING"};
  if (!strcmp(type, "text/uri-list"))
    offer->uris = true;
  for (size_t i = 0; i < G_N_ELEMENTS(formats); i++) {
    if (offer->text == formats[i])
      break;
    if (!strcmp(type, formats[i])) {
      offer->text = formats[i];
      break;
    }
  }
}
static void source_actions(void *d, struct wl_data_offer *o, uint32_t actions) {
  (void)d;
  (void)o;
  (void)actions;
}
static void action(void *d, struct wl_data_offer *o, uint32_t value) {
  (void)o;

  ((struct offer *)d)->action = value;
}
static const struct wl_data_offer_listener offer_listener = {
    mime, source_actions, action};
static void offered(void *data, struct wl_data_device *device,
                    struct wl_data_offer *proxy) {
  (void)data;
  (void)device;

  struct offer *offer = g_new0(struct offer, 1);
  offer->proxy = proxy;
  offer->drag_fd = -1;
  wl_data_offer_add_listener(proxy, &offer_listener, offer);
}
static void leave(void *data, struct wl_data_device *device) {
  (void)device;

  struct seat *s = data;
  g_clear_pointer(&s->drag, dispose);
}
static int request_fd(struct offer *offer, const char *type) {
  int fds[2];
  if (pipe2(fds, O_CLOEXEC) < 0)
    return -1;
  if (fcntl(fds[0], F_SETFL, O_NONBLOCK) < 0) {
    close(fds[0]);
    close(fds[1]);
    return -1;
  }
  wl_data_offer_receive(offer->proxy, type, fds[1]);
  close(fds[1]);
  wl_display_flush(display);
  return fds[0];
}
static void enter(void *data, struct wl_data_device *device, uint32_t serial,
                  struct wl_surface *surface, wl_fixed_t x, wl_fixed_t y,
                  struct wl_data_offer *proxy) {
  (void)x;
  (void)y;

  struct seat *s = data;
  leave(s, device);
  if (!proxy)
    return;
  s->drag = wl_data_offer_get_user_data(proxy);
  const char *type = surface != target ? NULL
                     : s->drag->uris   ? "text/uri-list"
                                       : s->drag->text;
  wl_data_offer_accept(proxy, serial, type);
  if (wl_data_offer_get_version(proxy) >= 3) {
    uint32_t copy = type ? WL_DATA_DEVICE_MANAGER_DND_ACTION_COPY : 0;
    wl_data_offer_set_actions(proxy, copy, copy);
  }
  // Request the pipe while the offer is live. Some compositors invalidate
  // sibling data-device offers as soon as SDL releases its own on drop.
  // Leave closes this pipe; only a confirmed drop can deliver it to the PTY.
  if (type)
    s->drag->drag_fd = request_fd(s->drag, type);
  else
    g_clear_pointer(&s->drag, dispose);
}
static void motion(void *data, struct wl_data_device *device, uint32_t t,
                   wl_fixed_t x, wl_fixed_t y) {
  (void)data;
  (void)device;
  (void)t;
  (void)x;
  (void)y;
}
static bool receive(struct offer *offer, int kind) {
  int fd =
      kind == CLIPBOARD_TEXT ? request_fd(offer, offer->text) : offer->drag_fd;
  if (fd < 0)
    return false;
  if (kind != CLIPBOARD_TEXT)
    offer->drag_fd = -1;
  struct transfer *t = g_new0(struct transfer, 1);
  t->fd = fd;
  t->kind = kind;
  t->last_read = SDL_GetTicks();
  t->drop = kind == CLIPBOARD_TEXT ? NULL : offer;
  t->bytes = g_byte_array_new();
  g_queue_push_tail(&transfers, t);
  mt_wake();
  return true;
}
static void drop(void *data, struct wl_data_device *device) {
  (void)device;

  struct seat *s = data;
  struct offer *offer = g_steal_pointer(&s->drag);
  if (offer && !receive(offer, offer->uris ? DROP_URIS : DROP_TEXT))
    dispose(offer);
}
static void selection(void *data, struct wl_data_device *device,
                      struct wl_data_offer *proxy) {
  (void)device;

  struct seat *s = data;
  g_clear_pointer(&s->selection, dispose);
  s->selection = proxy ? wl_data_offer_get_user_data(proxy) : NULL;
}
static const struct wl_data_device_listener device_listener = {
    offered, enter, leave, motion, drop, selection};

bool mt_drop_clipboard(void) {
  // Some compositors deliver clipboard offers only to the first data device
  // of a client. Use that offer when present; SDL still owns clipboard writes.
  for (GList *l = seats; l; l = l->next) {
    struct seat *s = l->data;
    if (s->selection && s->selection->text)
      return receive(s->selection, CLIPBOARD_TEXT);
  }
  return false;
}
bool mt_drop_pending(void) { return !g_queue_is_empty(&transfers); }
static void end_transfer(struct transfer *t) {
  close(t->fd);
  dispose(t->drop);
  if (t->bytes)
    g_byte_array_unref(t->bytes);
  g_free(t);
}
int mt_drop_read(const char **bytes, int *length, int timeout_ms) {
  g_clear_pointer(&delivered, g_byte_array_unref);
  struct transfer *t = g_queue_peek_head(&transfers);
  if (!t)
    return 0;
  // Keep later keyboard events behind the paste, including Enter. Pump SDL
  // so a same-client clipboard owner can service its Wayland send request.
  SDL_PumpEvents();
  struct pollfd ready = {.fd = t->fd, .events = POLLIN};
  if (poll(&ready, 1, timeout_ms < 0 ? 5 : MIN(timeout_ms, 5)) == 0 &&
      SDL_GetTicks() - t->last_read < 5000)
    return 0;
  unsigned char chunk[16384];
  // Bound work per pump so large or stalled sources don't block rendering.
  for (int i = 0; i < 8; i++) {
    ssize_t n = read(t->fd, chunk, sizeof(chunk));
    if (n > 0 && t->bytes->len + (size_t)n <= 1024 * 1024) {
      g_byte_array_append(t->bytes, chunk, n);
      t->last_read = SDL_GetTicks();
      continue;
    }
    if (n < 0 && errno == EINTR)
      continue;
    if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK) &&
        SDL_GetTicks() - t->last_read < 5000)
      return 0;
    int kind = 0;
    if (n == 0) {
      if (t->drop && t->drop->action == WL_DATA_DEVICE_MANAGER_DND_ACTION_COPY)
        wl_data_offer_finish(t->drop->proxy);
      delivered = g_steal_pointer(&t->bytes);
      *bytes = (const char *)delivered->data;
      *length = delivered->len;
      kind = t->kind;
    }
    if (n != 0)
      SDL_LogWarn(SDL_LOG_CATEGORY_APPLICATION, "OmaTerm: paste transfer %s",
                  n > 0 ? "exceeded the 1 MiB PTY input limit"
                        : "failed or timed out");
    g_queue_pop_head(&transfers);
    end_transfer(t);
    return kind;
  }
  return 0;
}
static void add_devices(void) {
  for (GList *l = seats; manager && l; l = l->next) {
    struct seat *s = l->data;
    if (!s->device) {
      s->device = wl_data_device_manager_get_data_device(manager, s->proxy);
      wl_data_device_add_listener(s->device, &device_listener, s);
    }
  }
}
static void global(void *data, struct wl_registry *r, uint32_t name,
                   const char *interface, uint32_t v) {
  (void)data;

  if (!strcmp(interface, wl_data_device_manager_interface.name) && !manager) {
    manager = wl_registry_bind(r, name, &wl_data_device_manager_interface,
                               MIN(v, 3u));
  } else if (!strcmp(interface, wl_seat_interface.name)) {
    struct seat *s = g_new0(struct seat, 1);
    s->name = name;
    s->proxy = wl_registry_bind(r, name, &wl_seat_interface, 1);
    seats = g_list_prepend(seats, s);
  } else
    return;
  add_devices();
}
static void free_seat(gpointer data) {
  struct seat *s = data;
  dispose(s->drag);
  dispose(s->selection);
  if (s->device) {
    if (wl_data_device_get_version(s->device) >= 2)
      wl_data_device_release(s->device);
    else
      wl_data_device_destroy(s->device);
  }
  wl_seat_destroy(s->proxy);
  g_free(s);
}
static void removed(void *data, struct wl_registry *r, uint32_t name) {
  (void)data;
  (void)r;

  for (GList *l = seats; l; l = l->next) {
    struct seat *s = l->data;
    if (s->name == name) {
      seats = g_list_delete_link(seats, l);
      free_seat(s);
      break;
    }
  }
}
static const struct wl_registry_listener registry_listener = {global, removed};

bool mt_drop_open(void) {
  display = wl_display_connect(NULL);
  if (!display)
    return SDL_SetError("Could not connect to Wayland");
  registry = wl_display_get_registry(display);
  wl_registry_add_listener(registry, &registry_listener, NULL);
  // Hyprland routes drops to the client's first wl_data_device. Register it
  // before sharing this connection with SDL for window, keyboard and mouse.
  if (wl_display_roundtrip(display) < 0) {
    mt_drop_close();
    return SDL_SetError("Wayland registry unavailable");
  }
  return SDL_SetPointerProperty(
      SDL_GetGlobalProperties(),
      SDL_PROP_GLOBAL_VIDEO_WAYLAND_WL_DISPLAY_POINTER, display);
}
void mt_drop_target(SDL_Window *window) {
  target =
      SDL_GetPointerProperty(SDL_GetWindowProperties(window),
                             SDL_PROP_WINDOW_WAYLAND_SURFACE_POINTER, NULL);
}
void mt_drop_close(void) {
  g_clear_pointer(&delivered, g_byte_array_unref);
  while (mt_drop_pending())
    end_transfer(g_queue_pop_head(&transfers));
  g_list_free_full(g_steal_pointer(&seats), free_seat);
  if (manager)
    wl_data_device_manager_destroy(g_steal_pointer(&manager));
  if (registry)
    wl_registry_destroy(g_steal_pointer(&registry));
  if (display)
    wl_display_disconnect(g_steal_pointer(&display));
  target = NULL;
}
