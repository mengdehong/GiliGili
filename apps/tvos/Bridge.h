#pragma once
#include <stdint.h>
#include <stddef.h>

// Calls to this interface are serialized by UIKit's main actor.
void *giligili_install(void *parent, const char *cache);
void giligili_close(void *host);
void giligili_export_result(int32_t result);
void giligili_key(void *host, const char *key);
void giligili_video_event(uint64_t id, const char *name, const uint8_t *json, size_t count);

// Physical pixel size packed into the high (width) and low (height) halves.
uint64_t giligili_picture_size(uint32_t fit, uint32_t width, uint32_t height, uint32_t source_width, uint32_t source_height);

// Worker threads only. Values are exclusively borrowed until return.
int32_t giligili_plan_comments(double *values, size_t count);

int64_t giligili_mpv_open(int64_t layer, const char *request);
void giligili_mpv_control(int64_t id, int32_t command, int64_t value);
char *giligili_mpv_poll(int64_t id);
void giligili_mpv_free(char *value);
