#pragma once
#include <stdint.h>
#include <stddef.h>

// Calls to this interface are serialized by UIKit's main actor.
void *lab_install(void *parent, const char *cache);
void lab_close(void *host);
void lab_key(void *host, const char *key);
void lab_video_event(uint64_t id, const char *name, const uint8_t *json, size_t count);

// Physical pixel size packed into the high (width) and low (height) halves.
uint64_t lab_picture_size(uint32_t fit, uint32_t width, uint32_t height, uint32_t source_width, uint32_t source_height);

// Worker threads only. Values are exclusively borrowed until return.
int32_t lab_plan_comments(double *values, size_t count);

int64_t lab_mpv_open(int64_t layer, const char *request);
void lab_mpv_control(int64_t id, int32_t command, int64_t value);
char *lab_mpv_poll(int64_t id);
void lab_mpv_free(char *value);
