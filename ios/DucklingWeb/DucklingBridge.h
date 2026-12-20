#ifndef DUCKLING_BRIDGE_H
#define DUCKLING_BRIDGE_H

#include <stddef.h>
#include <stdint.h>

void duckling_ios_free_string(char *ptr);
void duckling_ios_free_bytes(uint8_t *ptr, size_t len);

char *duckling_ios_init(const char *data_dir, const char *download_dir);
char *duckling_ios_poll_commands(void);
char *duckling_ios_handle_ipc(const char *source, int64_t tab_id, const char *payload);
uint8_t *duckling_ios_resolve_internal_url(const char *url, size_t *out_len);
char *duckling_ios_check_navigation(int64_t tab_id, const char *url, uint8_t is_main_frame);
char *duckling_ios_on_page_load(int64_t tab_id, uint8_t started, const char *url);
char *duckling_ios_on_title_changed(int64_t tab_id, const char *title);
char *duckling_ios_on_new_window_request(int64_t tab_id, const char *url);
char *duckling_ios_on_download_requested(const char *url, const char *suggested_filename);
char *duckling_ios_on_external_url(const char *url);
char *duckling_ios_on_clerk_cookies(int64_t tab_id, const char *cookie_header, uint8_t is_initial_link);
void duckling_ios_on_app_closing(void);

#endif
