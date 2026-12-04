#pragma once
#include <SDL3/SDL.h>
#include <wayland-client.h>

bool mt_drop_open(void);
void mt_drop_target(SDL_Window *window);
void mt_drop_close(void);
bool mt_drop_pending(void);
bool mt_drop_clipboard(void);
// The returned bytes remain valid until the next read.
int mt_drop_read(const char **bytes, int *length, int timeout_ms);
