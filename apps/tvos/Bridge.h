#pragma once
#include <stdbool.h>
#include <stdint.h>
#include <stddef.h>

// Calls to this interface are serialized by UIKit's main actor.
void *giligili_install(void *parent, const char *files, const char *cache);
void giligili_close(void *host);
void giligili_scan_qr_result(int32_t status, const uint8_t *bytes, size_t count);
void giligili_can_rotate(void *host, bool allowed);
void giligili_rotate_result(uint64_t request, bool ok);
void giligili_pip_mode(void *host, bool active);
void giligili_pip_result(uint64_t request, bool ok);
void giligili_clear_app_data_result(uint64_t request, bool ok);
void giligili_save_media_result(uint64_t request, bool ok, const char *message);
void giligili_web_session_result(uint64_t request, bool ok);
void giligili_suspend_background_downloads(void);
void giligili_open_url(void *host, const char *url);
void giligili_clipboard_suggestion(void *host, const char *url);
void giligili_key(void *host, const char *key);
void giligili_video_event(uint64_t id, const char *name, const uint8_t *json, size_t count);

void giligili_export_result(int32_t result);

// Physical pixel size packed into the high (width) and low (height) halves.
uint64_t giligili_picture_size(uint32_t fit, uint32_t width, uint32_t height, uint32_t source_width, uint32_t source_height);

// Worker threads only. Values are exclusively borrowed until return.
int32_t giligili_plan_comments(double *values, size_t count);
int32_t giligili_next_motion(double elapsed_ms, int64_t position_ms, float rate, int32_t active, double *state, size_t count);

int64_t giligili_mpv_open(int64_t layer, const char *request);
void giligili_mpv_control(int64_t id, int32_t command, int64_t value);
char *giligili_mpv_poll(int64_t id);
void giligili_mpv_free(char *value);
