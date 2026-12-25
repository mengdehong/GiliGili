#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <poll.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <sys/sysmacros.h>
#include <unistd.h>
#include <drm_fourcc.h>
#include <linux/dma-buf.h>
#include <linux/sync_file.h>

#ifndef DMA_BUF_BASE
#define DMA_BUF_BASE 'b'
#endif
#ifndef DMA_BUF_SYNC_READ
#define DMA_BUF_SYNC_READ (1 << 0)
#endif
#ifndef DMA_BUF_IOCTL_EXPORT_SYNC_FILE
struct dma_buf_export_sync_file {
    __u32 flags;
    __s32 fd;
};
#define DMA_BUF_IOCTL_EXPORT_SYNC_FILE _IOWR(DMA_BUF_BASE, 2, struct dma_buf_export_sync_file)
#endif
#include <libavutil/hwcontext.h>
#include <libavutil/hwcontext_drm.h>
#include <libavutil/hwcontext_vaapi.h>
#include <va/va.h>
#include <va/va_drmcommon.h>
#include <libplacebo/cache.h>
#include <libplacebo/vulkan.h>
#include "video/fmt-conversion.h"
#include "video/hwdec.h"
#include "video/mp_image_pool.h"
#include "video/vaapi.h"
#include "video/out/drm_params.h"
#include "video/out/gpu/context.h"
#include "video/out/gpu/libmpv_gpu.h"
#include "video/out/placebo/ra_pl.h"
#include "video/out/placebo/utils.h"

enum {
    GILIGILI_VK_INIT = 0x474701,
    GILIGILI_VK_TARGET = 0x474702,
    GILIGILI_VK_DECODED = 0x474703,
};

enum {
    GILIGILI_SOURCE_DMA = 0,
    GILIGILI_SOURCE_SW = 1,
};

enum {
    GILIGILI_FMT_NV12 = 0,
    GILIGILI_FMT_P010 = 1,
    GILIGILI_FMT_YUV420P = 2,
    GILIGILI_FMT_YUV420P10 = 3,
};

enum {
    GILIGILI_BUF_RGBA8 = 0,
    GILIGILI_BUF_RGB10A2 = 1,
    GILIGILI_BUF_RGBA16F = 2,
};

enum {
    GILIGILI_MEM_DMABUF = 0,
    GILIGILI_MEM_OPAQUE = 1,
};

enum {
    GILIGILI_VA_CACHE_CAP = 64,
    GILIGILI_DRM_CACHE_CAP = 64,
    GILIGILI_SLOT_COUNT = 5,
    GILIGILI_TRIM_VA_CACHE_BIT = 31,
};

struct giligili_dma_object {
    int fd;
    uint64_t size;
    uint64_t modifier;
};

struct giligili_dma_plane {
    uint32_t object_index;
    uint32_t offset;
    uint32_t stride;
};

struct giligili_sw_plane {
    const uint8_t *data;
    uint32_t stride;
    uint32_t width;
    uint32_t height;
};

struct giligili_decoded {
    struct mp_image *owner;
    void (*release)(struct mp_image *);
    bool (*download)(struct mp_image *, struct giligili_decoded *);
    uint64_t surface_id;
    uint64_t cache_generation;
    uint32_t source_kind;
    uint32_t pixel_format;
    uint32_t drm_fourcc;
    uint32_t coded_width;
    uint32_t coded_height;
    int32_t crop_x0, crop_y0, crop_x1, crop_y1;
    uint32_t num_objects;
    uint32_t num_planes;
    struct giligili_dma_object objects[4];
    struct giligili_dma_plane dma_planes[4];
    struct giligili_sw_plane sw_planes[3];
    int sync_fd;
    bool surface_is_new;
    double pts;
    uint32_t primaries, transfer, matrix, range;
    float chroma_x, chroma_y;
    float mastering_primaries[8], min_luma, max_luma, max_cll, max_fall;
};

struct giligili_vk_request {
    void *priv;
    bool (*accept)(void *, const struct giligili_decoded *);
};

struct giligili_vk_output {
    uint32_t width;
    uint32_t height;
    uint32_t index;
    uint32_t format;
    int release_fd;
    int ready_fd;
    int export_fd;
    uint32_t memory_kind;
    uint64_t slot_id;
    uint64_t modifier;
    uint64_t allocation_size;
    uint32_t stride;
    uint32_t offset;
    bool buffer_is_new;
    bool dedicated;
    uint8_t *pixels;
    float max_luma;
    float max_cll;
};

struct va_cache_entry {
    bool used;
    VASurfaceID surface;
    uint64_t surface_id;
    uint32_t pixel_format;
    uint32_t drm_fourcc;
    uint32_t coded_width;
    uint32_t coded_height;
    uint32_t num_objects;
    uint32_t num_planes;
    struct giligili_dma_object objects[4];
    struct giligili_dma_plane planes[4];
    uint64_t last_use;
};

struct drm_id_entry {
    bool used;
    const void *buf_data;
    const void *hwctx_data;
    uint64_t surface_id;
    uint32_t drm_fourcc;
    uint32_t coded_width;
    uint32_t coded_height;
    uint32_t num_objects;
    uint32_t num_planes;
    struct giligili_dma_object objects[4];
    uint64_t last_use;
};

struct slot {
    pl_tex tex;
    VkImage vk_image;
    VkDeviceMemory vk_memory;
    VkSemaphore signal_sem;
    VkSemaphore wait_sem;
    uint32_t width;
    uint32_t height;
    uint32_t format;
    uint32_t memory_kind;
    uint64_t slot_id;
    bool external;
    bool held;
    bool initialized;
};

struct state {
    struct ra_ctx ra;
    struct ra_tex target;
    mpv_drm_params_v2 drm;
    pl_log log;
    pl_vk_inst instance;
    pl_vulkan vk;
    pl_cache cache;
    PFN_vkGetSemaphoreFdKHR get_sem_fd;
    PFN_vkImportSemaphoreFdKHR import_sem_fd;
    PFN_vkGetMemoryFdKHR get_mem_fd;
    PFN_vkGetImageDrmFormatModifierPropertiesEXT get_mod_props;
    bool supports_dmabuf_export;
    bool supports_opaque_export;
    bool supports_sync_fd;
    bool allow_opaque_fd;
    bool prefer_opaque_fd;
    bool skip_vaapi_direct;
    bool va_vendor_checked;
    bool no_dmabuf_sync_file;
    VADisplay va_display;
    AVHWFramesContext *va_frames;
    uint64_t cache_generation;
    uint64_t next_surface_id;
    uint64_t next_slot_id;
    uint64_t access_seq;
    struct va_cache_entry va_cache[GILIGILI_VA_CACHE_CAP];
    struct drm_id_entry drm_cache[GILIGILI_DRM_CACHE_CAP];
    struct giligili_vk_output *out;
    struct slot slots[GILIGILI_SLOT_COUNT];
};

struct giligili_vk_config {
    int render_fd;
    uint8_t device_uuid[16];
    bool has_device_uuid;
    bool allow_opaque_fd;
    uint32_t max_size;
    uint32_t vendor_id;
    bool compute;
    bool supports_dmabuf_export;
    bool supports_opaque_export;
    bool supports_sync_fd;
    struct state *state;
    bool (*download)(struct state *, uint32_t, uint8_t *, size_t, int);
    void (*trim)(struct state *, uint32_t);
};

MPV_EXPORT uint32_t mpv_giligili_vulkan_abi_v1(void);

uint32_t mpv_giligili_vulkan_abi_v1(void)
{
    return 3;
}

static bool has_vk_ext(pl_vulkan vk, const char *name)
{
    for (int i = 0; i < vk->num_extensions; i++) {
        if (!strcmp(vk->extensions[i], name))
            return true;
    }
    return false;
}

static uint64_t fd_size(int fd, uint64_t hint)
{
    if (hint > 0)
        return hint;
    off_t end = lseek(fd, 0, SEEK_END);
    if (end > 0) {
        lseek(fd, 0, SEEK_SET);
        return (uint64_t)end;
    }
    return 0;
}

static void va_cache_clear(struct state *s)
{
    for (int i = 0; i < GILIGILI_VA_CACHE_CAP; i++) {
        if (!s->va_cache[i].used)
            continue;
        for (uint32_t o = 0; o < s->va_cache[i].num_objects && o < 4; o++) {
            if (s->va_cache[i].objects[o].fd >= 0)
                close(s->va_cache[i].objects[o].fd);
        }
        memset(&s->va_cache[i], 0, sizeof(s->va_cache[i]));
    }
    memset(s->drm_cache, 0, sizeof(s->drm_cache));
    s->va_display = NULL;
    s->va_frames = NULL;
    s->va_vendor_checked = false;
    s->cache_generation++;
}

void giligili_reset(struct libmpv_gpu_context *ctx)
{
    if (!ctx || !ctx->priv)
        return;
    va_cache_clear(ctx->priv);
}

static void release_image(struct mp_image *image)
{
    talloc_free(image);
}

static bool sw_planes(struct mp_image *image, struct giligili_decoded *out)
{
    if (!image)
        return false;
    int w = image->w;
    int h = image->h;
    if (w < 1 || h < 1 || w > 16384 || h > 16384)
        return false;
    int cw = (w + 1) / 2;
    int ch = (h + 1) / 2;
    enum AVPixelFormat avfmt = imgfmt2pixfmt(image->imgfmt);
    uint32_t fmt;
    uint32_t count;
    int widths[3] = {w, cw, cw};
    int heights[3] = {h, ch, ch};
    int row_bytes[3] = {0, 0, 0};
    if (image->imgfmt == IMGFMT_NV12) {
        fmt = GILIGILI_FMT_NV12;
        count = 2;
        row_bytes[0] = w;
        row_bytes[1] = cw * 2;
    } else if (image->imgfmt == IMGFMT_P010) {
        fmt = GILIGILI_FMT_P010;
        count = 2;
        row_bytes[0] = w * 2;
        row_bytes[1] = cw * 4;
    } else if (image->imgfmt == IMGFMT_420P) {
        fmt = GILIGILI_FMT_YUV420P;
        count = 3;
        row_bytes[0] = w;
        row_bytes[1] = cw;
        row_bytes[2] = cw;
    } else if (avfmt == AV_PIX_FMT_YUV420P10LE) {
        fmt = GILIGILI_FMT_YUV420P10;
        count = 3;
        row_bytes[0] = w * 2;
        row_bytes[1] = cw * 2;
        row_bytes[2] = cw * 2;
    } else {
        return false;
    }
    for (uint32_t i = 0; i < count; i++) {
        if (!image->planes[i] || image->stride[i] < row_bytes[i])
            return false;
        out->sw_planes[i] = (struct giligili_sw_plane){
            .data = image->planes[i],
            .stride = (uint32_t)image->stride[i],
            .width = (uint32_t)widths[i],
            .height = (uint32_t)heights[i],
        };
    }
    out->source_kind = GILIGILI_SOURCE_SW;
    out->pixel_format = fmt;
    out->coded_width = (uint32_t)w;
    out->coded_height = (uint32_t)h;
    out->num_objects = 0;
    out->num_planes = count;
    out->sync_fd = -1;
    out->owner = image;
    out->release = release_image;
    return true;
}

static bool download_image(struct mp_image *image, struct giligili_decoded *out)
{
    struct mp_image *sw = mp_image_hw_download(image, NULL);
    if (sw_planes(sw, out))
        return true;
    talloc_free(sw);
    return false;
}

static int export_objects_sync_fd(struct state *s, const struct giligili_dma_object *objs,
                                  uint32_t num_objects, bool *unsupported)
{
    *unsupported = false;
    if (s->no_dmabuf_sync_file) {
        *unsupported = true;
        return -1;
    }
    int merged = -1;
    for (uint32_t i = 0; i < num_objects; i++) {
        if (objs[i].fd < 0)
            continue;
        struct dma_buf_export_sync_file req = {
            .flags = DMA_BUF_SYNC_READ,
            .fd = -1,
        };
        if (ioctl(objs[i].fd, DMA_BUF_IOCTL_EXPORT_SYNC_FILE, &req) < 0) {
            int err = errno;
            if (merged >= 0)
                close(merged);
            if (err == ENOTTY || err == ENOSYS || err == EOPNOTSUPP || err == EINVAL) {
                s->no_dmabuf_sync_file = true;
                *unsupported = true;
            }
            return -1;
        }
        if (req.fd < 0)
            continue;
        if (merged < 0) {
            merged = req.fd;
        } else {
            struct sync_merge_data merge = {
                .name = "giligili",
                .fd2 = req.fd,
                .fence = -1,
            };
            if (ioctl(merged, SYNC_IOC_MERGE, &merge) < 0 || merge.fence < 0) {
                close(req.fd);
                close(merged);
                return -1;
            }
            close(req.fd);
            close(merged);
            merged = merge.fence;
        }
    }
    return merged;
}

static bool parse_va_descriptor(const VADRMPRIMESurfaceDescriptor *desc, bool composed,
                                int visible_w, int visible_h, struct va_cache_entry *entry)
{
    if (desc->num_objects < 1 || desc->num_objects > 4 ||
        desc->width < (uint32_t)visible_w || desc->height < (uint32_t)visible_h ||
        desc->width > 16384 || desc->height > 16384)
        return false;
    bool ten_bit = false;
    uint32_t num_planes = 0;
    struct giligili_dma_plane planes[4] = {0};
    if (composed) {
        if (desc->num_layers != 1)
            return false;
        uint32_t fmt = desc->layers[0].drm_format;
        if (fmt == DRM_FORMAT_NV12)
            ten_bit = false;
        else if (fmt == DRM_FORMAT_P010)
            ten_bit = true;
        else
            return false;
        num_planes = desc->layers[0].num_planes;
        if (num_planes < 2 || num_planes > 4)
            return false;
        for (uint32_t p = 0; p < num_planes; p++) {
            uint32_t obj = desc->layers[0].object_index[p];
            if (obj >= desc->num_objects ||
                desc->objects[obj].drm_format_modifier == DRM_FORMAT_MOD_INVALID ||
                desc->objects[obj].fd < 0 || desc->layers[0].pitch[p] == 0)
                return false;
            planes[p] = (struct giligili_dma_plane){
                .object_index = obj,
                .offset = desc->layers[0].offset[p],
                .stride = desc->layers[0].pitch[p],
            };
        }
    } else {
        if (desc->num_layers != 2 ||
            (desc->fourcc != VA_FOURCC_NV12 && desc->fourcc != VA_FOURCC_P010))
            return false;
        ten_bit = desc->fourcc == VA_FOURCC_P010;
        num_planes = 2;
        for (uint32_t i = 0; i < 2; i++) {
            uint32_t expected = ten_bit ? (i ? DRM_FORMAT_GR1616 : DRM_FORMAT_R16)
                                        : (i ? DRM_FORMAT_GR88 : DRM_FORMAT_R8);
            uint32_t obj = desc->layers[i].object_index[0];
            if (desc->layers[i].drm_format != expected || desc->layers[i].num_planes != 1 ||
                obj >= desc->num_objects ||
                desc->objects[obj].drm_format_modifier == DRM_FORMAT_MOD_INVALID ||
                desc->objects[obj].fd < 0 || desc->layers[i].pitch[0] == 0)
                return false;
            planes[i] = (struct giligili_dma_plane){
                .object_index = obj,
                .offset = desc->layers[i].offset[0],
                .stride = desc->layers[i].pitch[0],
            };
        }
    }
    entry->pixel_format = ten_bit ? GILIGILI_FMT_P010 : GILIGILI_FMT_NV12;
    entry->drm_fourcc = ten_bit ? DRM_FORMAT_P010 : DRM_FORMAT_NV12;
    entry->coded_width = desc->width;
    entry->coded_height = desc->height;
    entry->num_objects = desc->num_objects;
    entry->num_planes = num_planes;
    for (uint32_t o = 0; o < desc->num_objects; o++) {
        entry->objects[o] = (struct giligili_dma_object){
            .fd = desc->objects[o].fd,
            .size = fd_size(desc->objects[o].fd, desc->objects[o].size),
            .modifier = desc->objects[o].drm_format_modifier,
        };
    }
    memcpy(entry->planes, planes, sizeof(planes));
    return true;
}

static void close_va_desc_fds(const VADRMPRIMESurfaceDescriptor *desc)
{
    for (uint32_t i = 0; i < desc->num_objects && i < 4; i++) {
        if (desc->objects[i].fd >= 0)
            close(desc->objects[i].fd);
    }
}

static bool va_planes(struct state *s, struct mp_image *image, const struct mp_image_params *p,
                      struct giligili_decoded *out)
{
    if (s->skip_vaapi_direct || !image->hwctx)
        return false;
    VADisplay display = ra_get_native_resource(s->ra.ra, "VADisplay");
    if (!display)
        return false;
    AVHWFramesContext *frames = (void *)image->hwctx->data;
    AVVAAPIDeviceContext *va = frames->device_ctx->hwctx;
    if (va->display != display)
        return false;
    if (display != s->va_display || frames != s->va_frames) {
        va_cache_clear(s);
        s->va_display = display;
        s->va_frames = frames;
    }
    if (!s->va_vendor_checked) {
        s->va_vendor_checked = true;
        const char *vendor = vaQueryVendorString(display);
        if (vendor && (strstr(vendor, "NVIDIA") || strstr(vendor, "nvidia"))) {
            s->skip_vaapi_direct = true;
            return false;
        }
    }
    VASurfaceID id = va_surface_id(image);
    struct va_cache_entry *entry = NULL;
    int empty_slot = -1;
    int lru_slot = 0;
    for (int i = 0; i < GILIGILI_VA_CACHE_CAP; i++) {
        if (s->va_cache[i].used) {
            if (s->va_cache[i].surface == id) {
                entry = &s->va_cache[i];
                break;
            }
            if (s->va_cache[i].last_use < s->va_cache[lru_slot].last_use)
                lru_slot = i;
        } else if (empty_slot < 0) {
            empty_slot = i;
        }
    }
    bool is_new = false;
    if (!entry) {
        int slot_idx = empty_slot >= 0 ? empty_slot : lru_slot;
        entry = &s->va_cache[slot_idx];
        if (entry->used) {
            for (uint32_t o = 0; o < entry->num_objects && o < 4; o++) {
                if (entry->objects[o].fd >= 0)
                    close(entry->objects[o].fd);
            }
            memset(entry, 0, sizeof(*entry));
        }
        VADRMPRIMESurfaceDescriptor desc = {0};
        bool exported = false;
        if (vaExportSurfaceHandle(display, id, VA_SURFACE_ATTRIB_MEM_TYPE_DRM_PRIME_2,
                VA_EXPORT_SURFACE_READ_ONLY | VA_EXPORT_SURFACE_COMPOSED_LAYERS, &desc)
            == VA_STATUS_SUCCESS)
        {
            if (parse_va_descriptor(&desc, true, p->w, p->h, entry))
                exported = true;
            else
                close_va_desc_fds(&desc);
        }
        if (!exported) {
            memset(&desc, 0, sizeof(desc));
            if (vaExportSurfaceHandle(display, id, VA_SURFACE_ATTRIB_MEM_TYPE_DRM_PRIME_2,
                    VA_EXPORT_SURFACE_READ_ONLY | VA_EXPORT_SURFACE_SEPARATE_LAYERS, &desc)
                == VA_STATUS_SUCCESS)
            {
                if (parse_va_descriptor(&desc, false, p->w, p->h, entry))
                    exported = true;
                else
                    close_va_desc_fds(&desc);
            }
        }
        if (!exported)
            return false;
        entry->used = true;
        entry->surface = id;
        entry->surface_id = ++s->next_surface_id;
        is_new = true;
    }
    entry->last_use = ++s->access_seq;
    bool unsupported = false;
    int sync_fd = export_objects_sync_fd(s, entry->objects, entry->num_objects, &unsupported);
    if (sync_fd < 0) {
        if (!unsupported)
            return false;
        if (vaSyncSurface2(display, id, 200000000) != VA_STATUS_SUCCESS)
            return false;
    }
    out->owner = mp_image_new_ref(image);
    if (!out->owner) {
        if (sync_fd >= 0)
            close(sync_fd);
        return false;
    }
    out->release = release_image;
    out->download = download_image;
    out->surface_id = entry->surface_id;
    out->cache_generation = s->cache_generation;
    out->source_kind = GILIGILI_SOURCE_DMA;
    out->pixel_format = entry->pixel_format;
    out->drm_fourcc = entry->drm_fourcc;
    out->coded_width = entry->coded_width;
    out->coded_height = entry->coded_height;
    out->num_objects = entry->num_objects;
    out->num_planes = entry->num_planes;
    memcpy(out->objects, entry->objects, sizeof(out->objects));
    memcpy(out->dma_planes, entry->planes, sizeof(out->dma_planes));
    out->sync_fd = sync_fd;
    out->surface_is_new = is_new;
    return true;
}

static bool drmprime_planes(struct state *s, struct mp_image *image, const struct mp_image_params *p,
                            struct giligili_decoded *out)
{
    const AVDRMFrameDescriptor *desc = (const AVDRMFrameDescriptor *)image->planes[0];
    if (!desc || desc->nb_objects < 1 || desc->nb_objects > 4 || desc->nb_layers < 1)
        return false;
    bool ten_bit = false;
    uint32_t num_planes = 0;
    struct giligili_dma_plane planes[4] = {0};
    if (desc->nb_layers == 1) {
        uint32_t fmt = desc->layers[0].format;
        if (fmt == DRM_FORMAT_NV12)
            ten_bit = false;
        else if (fmt == DRM_FORMAT_P010)
            ten_bit = true;
        else
            return false;
        num_planes = (uint32_t)desc->layers[0].nb_planes;
        if (num_planes < 2 || num_planes > 4)
            return false;
        for (uint32_t i = 0; i < num_planes; i++) {
            int obj = desc->layers[0].planes[i].object_index;
            if (obj < 0 || obj >= desc->nb_objects ||
                desc->objects[obj].fd < 0 ||
                desc->objects[obj].format_modifier == DRM_FORMAT_MOD_INVALID ||
                desc->layers[0].planes[i].offset < 0 ||
                desc->layers[0].planes[i].pitch <= 0)
                return false;
            planes[i] = (struct giligili_dma_plane){
                .object_index = (uint32_t)obj,
                .offset = (uint32_t)desc->layers[0].planes[i].offset,
                .stride = (uint32_t)desc->layers[0].planes[i].pitch,
            };
        }
    } else if (desc->nb_layers == 2) {
        if (desc->layers[0].format == DRM_FORMAT_R8 && desc->layers[1].format == DRM_FORMAT_GR88)
            ten_bit = false;
        else if (desc->layers[0].format == DRM_FORMAT_R16 && desc->layers[1].format == DRM_FORMAT_GR1616)
            ten_bit = true;
        else
            return false;
        num_planes = 2;
        for (uint32_t i = 0; i < 2; i++) {
            int obj = desc->layers[i].planes[0].object_index;
            if (desc->layers[i].nb_planes != 1 || obj < 0 || obj >= desc->nb_objects ||
                desc->objects[obj].fd < 0 ||
                desc->objects[obj].format_modifier == DRM_FORMAT_MOD_INVALID ||
                desc->layers[i].planes[0].offset < 0 ||
                desc->layers[i].planes[0].pitch <= 0)
                return false;
            planes[i] = (struct giligili_dma_plane){
                .object_index = (uint32_t)obj,
                .offset = (uint32_t)desc->layers[i].planes[0].offset,
                .stride = (uint32_t)desc->layers[i].planes[0].pitch,
            };
        }
    } else {
        return false;
    }
    for (int o = 0; o < desc->nb_objects; o++) {
        out->objects[o] = (struct giligili_dma_object){
            .fd = desc->objects[o].fd,
            .size = fd_size(desc->objects[o].fd, desc->objects[o].size),
            .modifier = desc->objects[o].format_modifier,
        };
    }
    bool unsupported = false;
    int sync_fd = export_objects_sync_fd(s, out->objects, (uint32_t)desc->nb_objects, &unsupported);
    if (sync_fd < 0)
        return false;
    uint32_t fourcc = ten_bit ? DRM_FORMAT_P010 : DRM_FORMAT_NV12;
    uint64_t surface_id = 0;
    bool is_new = true;
    if (image->hwctx && image->bufs[0]) {
        const void *key = image->bufs[0]->data;
        const void *hwctx_data = image->hwctx->data;
        struct drm_id_entry *entry = NULL;
        int empty_slot = -1;
        int lru_slot = 0;
        for (int i = 0; i < GILIGILI_DRM_CACHE_CAP; i++) {
            struct drm_id_entry *cand = &s->drm_cache[i];
            if (cand->used) {
                bool matched = cand->buf_data == key &&
                    cand->hwctx_data == hwctx_data &&
                    cand->drm_fourcc == fourcc &&
                    cand->coded_width == (uint32_t)p->w &&
                    cand->coded_height == (uint32_t)p->h &&
                    cand->num_objects == (uint32_t)desc->nb_objects &&
                    cand->num_planes == num_planes;
                for (int o = 0; matched && o < desc->nb_objects; o++) {
                    matched = cand->objects[o].fd == out->objects[o].fd &&
                        cand->objects[o].size == out->objects[o].size &&
                        cand->objects[o].modifier == out->objects[o].modifier;
                }
                if (matched) {
                    entry = cand;
                    break;
                }
                if (cand->last_use < s->drm_cache[lru_slot].last_use)
                    lru_slot = i;
            } else if (empty_slot < 0) {
                empty_slot = i;
            }
        }
        if (entry) {
            is_new = false;
        } else {
            entry = &s->drm_cache[empty_slot >= 0 ? empty_slot : lru_slot];
            entry->used = true;
            entry->buf_data = key;
            entry->hwctx_data = hwctx_data;
            entry->surface_id = ++s->next_surface_id;
            entry->drm_fourcc = fourcc;
            entry->coded_width = (uint32_t)p->w;
            entry->coded_height = (uint32_t)p->h;
            entry->num_objects = (uint32_t)desc->nb_objects;
            entry->num_planes = num_planes;
            memcpy(entry->objects, out->objects, sizeof(entry->objects));
        }
        entry->last_use = ++s->access_seq;
        surface_id = entry->surface_id;
    } else {
        surface_id = ++s->next_surface_id;
    }
    out->owner = mp_image_new_ref(image);
    if (!out->owner) {
        if (sync_fd >= 0)
            close(sync_fd);
        return false;
    }
    out->release = release_image;
    out->download = download_image;
    out->surface_id = surface_id;
    out->cache_generation = s->cache_generation;
    out->source_kind = GILIGILI_SOURCE_DMA;
    out->pixel_format = ten_bit ? GILIGILI_FMT_P010 : GILIGILI_FMT_NV12;
    out->drm_fourcc = fourcc;
    out->coded_width = (uint32_t)p->w;
    out->coded_height = (uint32_t)p->h;
    out->num_objects = (uint32_t)desc->nb_objects;
    out->num_planes = num_planes;
    memcpy(out->dma_planes, planes, sizeof(planes));
    out->sync_fd = sync_fd;
    out->surface_is_new = is_new;
    return true;
}

bool giligili_decoded(struct libmpv_gpu_context *ctx, mpv_render_param *params, struct mp_image *image)
{
    struct giligili_vk_output *out =
        get_mpv_render_param(params, (mpv_render_param_type)GILIGILI_VK_TARGET, NULL);
    if (image && out) {
        out->max_luma = image->params.color.hdr.max_luma;
        out->max_cll = image->params.color.hdr.max_cll;
    }
    struct giligili_vk_request *request =
        get_mpv_render_param(params, (mpv_render_param_type)GILIGILI_VK_DECODED, NULL);
    if (!request || !request->accept || !image || !image->bufs[0])
        return false;
    struct state *s = ctx->priv;
    struct mp_image_params resolved = image->params;
    mp_image_params_guess_csp(&resolved);
    const struct mp_image_params *p = &resolved;
    if (p->vflip || p->rotate || p->repr.dovi ||
        p->repr.sys == PL_COLOR_SYSTEM_DOLBYVISION || image->enhancement_layer ||
        p->w < 1 || p->h < 1 || p->w > 16384 || p->h > 16384)
        return false;
    int32_t x0 = p->crop.x0;
    int32_t y0 = p->crop.y0;
    int32_t x1 = p->crop.x1 > 0 ? p->crop.x1 : p->w;
    int32_t y1 = p->crop.y1 > 0 ? p->crop.y1 : p->h;
    if (x0 < 0 || y0 < 0 || x1 <= x0 || y1 <= y0 || x1 > p->w || y1 > p->h)
        return false;
    const struct pl_hdr_metadata *hdr = &p->color.hdr;
    struct giligili_decoded frame = {
        .crop_x0 = x0,
        .crop_y0 = y0,
        .crop_x1 = x1,
        .crop_y1 = y1,
        .sync_fd = -1,
        .pts = image->pts,
        .primaries = p->color.primaries == PL_COLOR_PRIM_BT_709 ? 1 :
                     p->color.primaries == PL_COLOR_PRIM_BT_2020 ? 2 :
                     p->color.primaries == PL_COLOR_PRIM_BT_601_525 ? 3 :
                     p->color.primaries == PL_COLOR_PRIM_BT_601_625 ? 4 : 0,
        .transfer = p->color.transfer == PL_COLOR_TRC_BT_1886 ? 1 :
                    p->color.transfer == PL_COLOR_TRC_PQ ? 2 :
                    p->color.transfer == PL_COLOR_TRC_SRGB ? 3 :
                    p->color.transfer == PL_COLOR_TRC_GAMMA22 ? 4 :
                    p->color.transfer == PL_COLOR_TRC_HLG ? 5 : 0,
        .matrix = p->repr.sys == PL_COLOR_SYSTEM_BT_709 ? 1 :
                  p->repr.sys == PL_COLOR_SYSTEM_BT_2020_NC ? 2 :
                  p->repr.sys == PL_COLOR_SYSTEM_BT_601 ? 3 : 0,
        .range = p->repr.levels == PL_COLOR_LEVELS_LIMITED ? 1 :
                 p->repr.levels == PL_COLOR_LEVELS_FULL ? 2 : 0,
        .mastering_primaries = {
            hdr->prim.red.x, hdr->prim.red.y, hdr->prim.green.x, hdr->prim.green.y,
            hdr->prim.blue.x, hdr->prim.blue.y, hdr->prim.white.x, hdr->prim.white.y,
        },
        .min_luma = hdr->min_luma,
        .max_luma = hdr->max_luma,
        .max_cll = hdr->max_cll,
        .max_fall = hdr->max_fall,
    };
    pl_chroma_location_offset(p->chroma_location, &frame.chroma_x, &frame.chroma_y);
    if (image->imgfmt == IMGFMT_VAAPI) {
        if (!va_planes(s, image, p, &frame))
            return false;
    } else if (image->imgfmt == IMGFMT_DRMPRIME) {
        if (!drmprime_planes(s, image, p, &frame))
            return false;
    } else {
        struct mp_image *sw = mp_image_new_ref(image);
        if (!sw_planes(sw, &frame)) {
            talloc_free(sw);
            return false;
        }
    }
    bool accepted = request->accept(request->priv, &frame);
    if (!accepted) {
        if (frame.sync_fd >= 0)
            close(frame.sync_fd);
        release_image(frame.owner);
    }
    return accepted;
}

bool giligili_size(mpv_render_param *params, int *width, int *height)
{
    struct giligili_vk_output *out =
        get_mpv_render_param(params, (mpv_render_param_type)GILIGILI_VK_TARGET, NULL);
    if (!out || !out->width || !out->height || out->width > INT_MAX || out->height > INT_MAX)
        return false;
    *width = (int)out->width;
    *height = (int)out->height;
    return true;
}

static VkPhysicalDevice match_device(VkInstance instance, int fd, const uint8_t uuid[16],
                                     bool has_uuid)
{
    struct stat st = {0};
    bool has_fd = fd >= 0 && fstat(fd, &st) == 0;
    uint32_t count = 0;
    if (vkEnumeratePhysicalDevices(instance, &count, NULL) || !count)
        return VK_NULL_HANDLE;
    VkPhysicalDevice *devices = talloc_array(NULL, VkPhysicalDevice, count);
    if (!devices)
        return VK_NULL_HANDLE;
    VkPhysicalDevice found = VK_NULL_HANDLE;
    if (vkEnumeratePhysicalDevices(instance, &count, devices) == VK_SUCCESS) {
        for (uint32_t i = 0; i < count; i++) {
            VkPhysicalDeviceIDProperties id = {
                .sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ID_PROPERTIES,
            };
            VkPhysicalDeviceDrmPropertiesEXT drm = {
                .sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DRM_PROPERTIES_EXT,
                .pNext = &id,
            };
            VkPhysicalDeviceProperties2 props = {
                .sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROPERTIES_2,
                .pNext = &drm,
            };
            vkGetPhysicalDeviceProperties2(devices[i], &props);
            if (props.properties.deviceType == VK_PHYSICAL_DEVICE_TYPE_CPU)
                continue;
            if (has_uuid) {
                if (memcmp(id.deviceUUID, uuid, 16) == 0) {
                    found = devices[i];
                    break;
                }
            } else if (has_fd) {
                if (drm.hasRender && makedev(drm.renderMajor, drm.renderMinor) == st.st_rdev) {
                    found = devices[i];
                    break;
                }
            } else if (!found) {
                found = devices[i];
            }
        }
    }
    talloc_free(devices);
    return found;
}

static VkFormat slot_vk_format(uint32_t format)
{
    switch (format) {
    case GILIGILI_BUF_RGB10A2:
        return VK_FORMAT_A2B10G10R10_UNORM_PACK32;
    case GILIGILI_BUF_RGBA16F:
        return VK_FORMAT_R16G16B16A16_SFLOAT;
    default:
        return VK_FORMAT_R8G8B8A8_UNORM;
    }
}

static uint32_t slot_ext_qf(uint32_t memory_kind)
{
    return memory_kind == GILIGILI_MEM_DMABUF
        ? VK_QUEUE_FAMILY_FOREIGN_EXT
        : VK_QUEUE_FAMILY_EXTERNAL;
}

static void destroy_slot_image(struct state *s, struct slot *slot)
{
    if (slot->tex)
        pl_tex_destroy(s->vk->gpu, &slot->tex);
    if (slot->vk_image) {
        vkDestroyImage(s->vk->device, slot->vk_image, NULL);
        slot->vk_image = VK_NULL_HANDLE;
    }
    if (slot->vk_memory) {
        vkFreeMemory(s->vk->device, slot->vk_memory, NULL);
        slot->vk_memory = VK_NULL_HANDLE;
    }
    slot->width = 0;
    slot->height = 0;
    slot->format = 0;
    slot->external = false;
    slot->held = false;
    slot->initialized = false;
}

static bool find_memory_type(VkPhysicalDevice phys, uint32_t bits, uint32_t *out_type)
{
    VkPhysicalDeviceMemoryProperties props;
    vkGetPhysicalDeviceMemoryProperties(phys, &props);
    for (uint32_t i = 0; i < props.memoryTypeCount; i++) {
        if ((bits & (1u << i)) &&
            (props.memoryTypes[i].propertyFlags & VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT))
        {
            *out_type = i;
            return true;
        }
    }
    for (uint32_t i = 0; i < props.memoryTypeCount; i++) {
        if (bits & (1u << i)) {
            *out_type = i;
            return true;
        }
    }
    return false;
}

static bool create_dmabuf_slot(struct state *s, struct slot *slot, uint32_t width, uint32_t height,
                               uint32_t format, VkImageUsageFlags usage,
                               struct giligili_vk_output *out)
{
    if (!s->supports_dmabuf_export || !s->get_mem_fd || !s->get_mod_props)
        return false;
    VkFormat vk_fmt = slot_vk_format(format);
    VkDrmFormatModifierPropertiesListEXT mod_list = {
        .sType = VK_STRUCTURE_TYPE_DRM_FORMAT_MODIFIER_PROPERTIES_LIST_EXT,
    };
    VkFormatProperties2 fmt_props = {
        .sType = VK_STRUCTURE_TYPE_FORMAT_PROPERTIES_2,
        .pNext = &mod_list,
    };
    vkGetPhysicalDeviceFormatProperties2(s->vk->phys_device, vk_fmt, &fmt_props);
    if (!mod_list.drmFormatModifierCount)
        return false;
    uint32_t count = mod_list.drmFormatModifierCount;
    VkDrmFormatModifierPropertiesEXT *mods =
        talloc_array(NULL, VkDrmFormatModifierPropertiesEXT, count);
    uint64_t *usable = talloc_array(NULL, uint64_t, count);
    if (!mods || !usable) {
        talloc_free(mods);
        talloc_free(usable);
        return false;
    }
    mod_list.pDrmFormatModifierProperties = mods;
    vkGetPhysicalDeviceFormatProperties2(s->vk->phys_device, vk_fmt, &fmt_props);
    const VkFormatFeatureFlags required =
        VK_FORMAT_FEATURE_COLOR_ATTACHMENT_BIT |
        VK_FORMAT_FEATURE_SAMPLED_IMAGE_BIT |
        VK_FORMAT_FEATURE_SAMPLED_IMAGE_FILTER_LINEAR_BIT |
        VK_FORMAT_FEATURE_TRANSFER_SRC_BIT |
        VK_FORMAT_FEATURE_TRANSFER_DST_BIT;
    uint32_t usable_count = 0;
    bool has_linear = false;
    for (uint32_t i = 0; i < count; i++) {
        if (mods[i].drmFormatModifierPlaneCount != 1 ||
            (mods[i].drmFormatModifierTilingFeatures & required) != required)
            continue;
        VkPhysicalDeviceImageDrmFormatModifierInfoEXT mod_info = {
            .sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_IMAGE_DRM_FORMAT_MODIFIER_INFO_EXT,
            .drmFormatModifier = mods[i].drmFormatModifier,
            .sharingMode = VK_SHARING_MODE_EXCLUSIVE,
        };
        VkPhysicalDeviceExternalImageFormatInfo ext_info = {
            .sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTERNAL_IMAGE_FORMAT_INFO,
            .pNext = &mod_info,
            .handleType = VK_EXTERNAL_MEMORY_HANDLE_TYPE_DMA_BUF_BIT_EXT,
        };
        VkPhysicalDeviceImageFormatInfo2 img_info = {
            .sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_IMAGE_FORMAT_INFO_2,
            .pNext = &ext_info,
            .format = vk_fmt,
            .type = VK_IMAGE_TYPE_2D,
            .tiling = VK_IMAGE_TILING_DRM_FORMAT_MODIFIER_EXT,
            .usage = usage,
        };
        VkExternalImageFormatProperties ext_props = {
            .sType = VK_STRUCTURE_TYPE_EXTERNAL_IMAGE_FORMAT_PROPERTIES,
        };
        VkImageFormatProperties2 img_props = {
            .sType = VK_STRUCTURE_TYPE_IMAGE_FORMAT_PROPERTIES_2,
            .pNext = &ext_props,
        };
        if (vkGetPhysicalDeviceImageFormatProperties2(s->vk->phys_device, &img_info, &img_props)
            != VK_SUCCESS)
            continue;
        const VkExternalMemoryFeatureFlags required_mem =
            VK_EXTERNAL_MEMORY_FEATURE_EXPORTABLE_BIT |
            VK_EXTERNAL_MEMORY_FEATURE_IMPORTABLE_BIT;
        if ((ext_props.externalMemoryProperties.externalMemoryFeatures & required_mem) != required_mem)
            continue;
        if (mods[i].drmFormatModifier == DRM_FORMAT_MOD_LINEAR)
            has_linear = true;
        else
            usable[usable_count++] = mods[i].drmFormatModifier;
    }
    if (has_linear)
        usable[usable_count++] = DRM_FORMAT_MOD_LINEAR;
    talloc_free(mods);
    if (!usable_count) {
        talloc_free(usable);
        return false;
    }
    VkImageDrmFormatModifierListCreateInfoEXT list_info = {
        .sType = VK_STRUCTURE_TYPE_IMAGE_DRM_FORMAT_MODIFIER_LIST_CREATE_INFO_EXT,
        .drmFormatModifierCount = usable_count,
        .pDrmFormatModifiers = usable,
    };
    VkExternalMemoryImageCreateInfo ext_img = {
        .sType = VK_STRUCTURE_TYPE_EXTERNAL_MEMORY_IMAGE_CREATE_INFO,
        .pNext = &list_info,
        .handleTypes = VK_EXTERNAL_MEMORY_HANDLE_TYPE_DMA_BUF_BIT_EXT,
    };
    VkImageCreateInfo img_ci = {
        .sType = VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO,
        .pNext = &ext_img,
        .imageType = VK_IMAGE_TYPE_2D,
        .format = vk_fmt,
        .extent = {width, height, 1},
        .mipLevels = 1,
        .arrayLayers = 1,
        .samples = VK_SAMPLE_COUNT_1_BIT,
        .tiling = VK_IMAGE_TILING_DRM_FORMAT_MODIFIER_EXT,
        .usage = usage,
        .sharingMode = VK_SHARING_MODE_EXCLUSIVE,
        .initialLayout = VK_IMAGE_LAYOUT_UNDEFINED,
    };
    VkImage image = VK_NULL_HANDLE;
    VkResult res = vkCreateImage(s->vk->device, &img_ci, NULL, &image);
    talloc_free(usable);
    if (res != VK_SUCCESS)
        return false;
    VkMemoryRequirements req;
    vkGetImageMemoryRequirements(s->vk->device, image, &req);
    uint32_t mem_type = 0;
    if (!find_memory_type(s->vk->phys_device, req.memoryTypeBits, &mem_type)) {
        vkDestroyImage(s->vk->device, image, NULL);
        return false;
    }
    VkMemoryDedicatedAllocateInfo dedicated = {
        .sType = VK_STRUCTURE_TYPE_MEMORY_DEDICATED_ALLOCATE_INFO,
        .image = image,
    };
    VkExportMemoryAllocateInfo export_mem = {
        .sType = VK_STRUCTURE_TYPE_EXPORT_MEMORY_ALLOCATE_INFO,
        .pNext = &dedicated,
        .handleTypes = VK_EXTERNAL_MEMORY_HANDLE_TYPE_DMA_BUF_BIT_EXT,
    };
    VkMemoryAllocateInfo alloc_ci = {
        .sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,
        .pNext = &export_mem,
        .allocationSize = req.size,
        .memoryTypeIndex = mem_type,
    };
    VkDeviceMemory mem = VK_NULL_HANDLE;
    if (vkAllocateMemory(s->vk->device, &alloc_ci, NULL, &mem) != VK_SUCCESS ||
        vkBindImageMemory(s->vk->device, image, mem, 0) != VK_SUCCESS)
    {
        if (mem)
            vkFreeMemory(s->vk->device, mem, NULL);
        vkDestroyImage(s->vk->device, image, NULL);
        return false;
    }
    VkImageDrmFormatModifierPropertiesEXT chosen = {
        .sType = VK_STRUCTURE_TYPE_IMAGE_DRM_FORMAT_MODIFIER_PROPERTIES_EXT,
    };
    if (s->get_mod_props(s->vk->device, image, &chosen) != VK_SUCCESS) {
        vkFreeMemory(s->vk->device, mem, NULL);
        vkDestroyImage(s->vk->device, image, NULL);
        return false;
    }
    VkImageSubresource sub = {
        .aspectMask = VK_IMAGE_ASPECT_MEMORY_PLANE_0_BIT_EXT,
    };
    VkSubresourceLayout layout = {0};
    vkGetImageSubresourceLayout(s->vk->device, image, &sub, &layout);
    VkMemoryGetFdInfoKHR fd_info = {
        .sType = VK_STRUCTURE_TYPE_MEMORY_GET_FD_INFO_KHR,
        .memory = mem,
        .handleType = VK_EXTERNAL_MEMORY_HANDLE_TYPE_DMA_BUF_BIT_EXT,
    };
    int fd = -1;
    if (s->get_mem_fd(s->vk->device, &fd_info, &fd) != VK_SUCCESS || fd < 0) {
        vkFreeMemory(s->vk->device, mem, NULL);
        vkDestroyImage(s->vk->device, image, NULL);
        return false;
    }
    slot->vk_image = image;
    slot->vk_memory = mem;
    slot->memory_kind = GILIGILI_MEM_DMABUF;
    out->export_fd = fd;
    out->memory_kind = GILIGILI_MEM_DMABUF;
    out->modifier = chosen.drmFormatModifier;
    out->allocation_size = req.size;
    out->offset = (uint32_t)layout.offset;
    out->stride = (uint32_t)layout.rowPitch;
    out->dedicated = true;
    return true;
}

static bool create_opaque_slot(struct state *s, struct slot *slot, uint32_t width, uint32_t height,
                               uint32_t format, VkImageUsageFlags usage,
                               struct giligili_vk_output *out)
{
    if (!s->allow_opaque_fd || !s->supports_opaque_export || !s->get_mem_fd)
        return false;
    VkFormat vk_fmt = slot_vk_format(format);
    VkPhysicalDeviceExternalImageFormatInfo ext_info = {
        .sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTERNAL_IMAGE_FORMAT_INFO,
        .handleType = VK_EXTERNAL_MEMORY_HANDLE_TYPE_OPAQUE_FD_BIT,
    };
    VkPhysicalDeviceImageFormatInfo2 img_info = {
        .sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_IMAGE_FORMAT_INFO_2,
        .pNext = &ext_info,
        .format = vk_fmt,
        .type = VK_IMAGE_TYPE_2D,
        .tiling = VK_IMAGE_TILING_OPTIMAL,
        .usage = usage,
    };
    VkExternalImageFormatProperties ext_props = {
        .sType = VK_STRUCTURE_TYPE_EXTERNAL_IMAGE_FORMAT_PROPERTIES,
    };
    VkImageFormatProperties2 img_props = {
        .sType = VK_STRUCTURE_TYPE_IMAGE_FORMAT_PROPERTIES_2,
        .pNext = &ext_props,
    };
    if (vkGetPhysicalDeviceImageFormatProperties2(s->vk->phys_device, &img_info, &img_props)
        != VK_SUCCESS ||
        !(ext_props.externalMemoryProperties.externalMemoryFeatures &
          VK_EXTERNAL_MEMORY_FEATURE_EXPORTABLE_BIT))
        return false;
    VkExternalMemoryImageCreateInfo ext_img = {
        .sType = VK_STRUCTURE_TYPE_EXTERNAL_MEMORY_IMAGE_CREATE_INFO,
        .handleTypes = VK_EXTERNAL_MEMORY_HANDLE_TYPE_OPAQUE_FD_BIT,
    };
    VkImageCreateInfo img_ci = {
        .sType = VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO,
        .pNext = &ext_img,
        .imageType = VK_IMAGE_TYPE_2D,
        .format = vk_fmt,
        .extent = {width, height, 1},
        .mipLevels = 1,
        .arrayLayers = 1,
        .samples = VK_SAMPLE_COUNT_1_BIT,
        .tiling = VK_IMAGE_TILING_OPTIMAL,
        .usage = usage,
        .sharingMode = VK_SHARING_MODE_EXCLUSIVE,
        .initialLayout = VK_IMAGE_LAYOUT_UNDEFINED,
    };
    VkImage image = VK_NULL_HANDLE;
    if (vkCreateImage(s->vk->device, &img_ci, NULL, &image) != VK_SUCCESS)
        return false;
    VkMemoryRequirements req;
    vkGetImageMemoryRequirements(s->vk->device, image, &req);
    uint32_t mem_type = 0;
    if (!find_memory_type(s->vk->phys_device, req.memoryTypeBits, &mem_type)) {
        vkDestroyImage(s->vk->device, image, NULL);
        return false;
    }
    VkMemoryDedicatedAllocateInfo dedicated = {
        .sType = VK_STRUCTURE_TYPE_MEMORY_DEDICATED_ALLOCATE_INFO,
        .image = image,
    };
    VkExportMemoryAllocateInfo export_mem = {
        .sType = VK_STRUCTURE_TYPE_EXPORT_MEMORY_ALLOCATE_INFO,
        .pNext = &dedicated,
        .handleTypes = VK_EXTERNAL_MEMORY_HANDLE_TYPE_OPAQUE_FD_BIT,
    };
    VkMemoryAllocateInfo alloc_ci = {
        .sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,
        .pNext = &export_mem,
        .allocationSize = req.size,
        .memoryTypeIndex = mem_type,
    };
    VkDeviceMemory mem = VK_NULL_HANDLE;
    if (vkAllocateMemory(s->vk->device, &alloc_ci, NULL, &mem) != VK_SUCCESS ||
        vkBindImageMemory(s->vk->device, image, mem, 0) != VK_SUCCESS)
    {
        if (mem)
            vkFreeMemory(s->vk->device, mem, NULL);
        vkDestroyImage(s->vk->device, image, NULL);
        return false;
    }
    VkMemoryGetFdInfoKHR fd_info = {
        .sType = VK_STRUCTURE_TYPE_MEMORY_GET_FD_INFO_KHR,
        .memory = mem,
        .handleType = VK_EXTERNAL_MEMORY_HANDLE_TYPE_OPAQUE_FD_BIT,
    };
    int fd = -1;
    if (s->get_mem_fd(s->vk->device, &fd_info, &fd) != VK_SUCCESS || fd < 0) {
        vkFreeMemory(s->vk->device, mem, NULL);
        vkDestroyImage(s->vk->device, image, NULL);
        return false;
    }
    slot->vk_image = image;
    slot->vk_memory = mem;
    slot->memory_kind = GILIGILI_MEM_OPAQUE;
    out->export_fd = fd;
    out->memory_kind = GILIGILI_MEM_OPAQUE;
    out->modifier = 0;
    out->allocation_size = req.size;
    out->offset = 0;
    out->stride = 0;
    out->dedicated = true;
    return true;
}

static bool ensure_slot_semaphores(struct state *s, struct slot *slot)
{
    if (!slot->signal_sem) {
        VkExportSemaphoreCreateInfo export_sem = {
            .sType = VK_STRUCTURE_TYPE_EXPORT_SEMAPHORE_CREATE_INFO,
            .handleTypes = VK_EXTERNAL_SEMAPHORE_HANDLE_TYPE_SYNC_FD_BIT,
        };
        VkSemaphoreCreateInfo ci = {
            .sType = VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO,
            .pNext = &export_sem,
        };
        if (vkCreateSemaphore(s->vk->device, &ci, NULL, &slot->signal_sem) != VK_SUCCESS)
            return false;
    }
    if (!slot->wait_sem) {
        VkSemaphoreCreateInfo ci = {
            .sType = VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO,
        };
        if (vkCreateSemaphore(s->vk->device, &ci, NULL, &slot->wait_sem) != VK_SUCCESS)
            return false;
    }
    return true;
}

enum release_sync_result {
    RELEASE_SYNC_NONE = 0,
    RELEASE_SYNC_IMPORTED = 1,
    RELEASE_SYNC_FAILED = 2,
};

static bool wait_sync_fd(int fd, int timeout_ms)
{
    struct pollfd pfd = {
        .fd = fd,
        .events = POLLIN,
    };
    int ret;
    do {
        ret = poll(&pfd, 1, timeout_ms);
    } while (ret < 0 && errno == EINTR);
    return ret > 0 && (pfd.revents & POLLIN) && !(pfd.revents & (POLLERR | POLLNVAL));
}

static enum release_sync_result import_release_semaphore(struct state *s, struct slot *slot,
                                                         int *release_fd)
{
    if (!release_fd || *release_fd < 0)
        return RELEASE_SYNC_NONE;
    if (s->import_sem_fd && slot->wait_sem) {
        VkImportSemaphoreFdInfoKHR info = {
            .sType = VK_STRUCTURE_TYPE_IMPORT_SEMAPHORE_FD_INFO_KHR,
            .semaphore = slot->wait_sem,
            .flags = VK_SEMAPHORE_IMPORT_TEMPORARY_BIT,
            .handleType = VK_EXTERNAL_SEMAPHORE_HANDLE_TYPE_SYNC_FD_BIT,
            .fd = *release_fd,
        };
        if (s->import_sem_fd(s->vk->device, &info) == VK_SUCCESS) {
            *release_fd = -1;
            return RELEASE_SYNC_IMPORTED;
        }
    }
    bool ready = wait_sync_fd(*release_fd, 2000);
    close(*release_fd);
    *release_fd = -1;
    return ready ? RELEASE_SYNC_NONE : RELEASE_SYNC_FAILED;
}

static void trim(struct state *s, uint32_t mask)
{
    if (mask & (1u << GILIGILI_TRIM_VA_CACHE_BIT))
        va_cache_clear(s);
    bool finished = false;
    for (int i = 0; i < GILIGILI_SLOT_COUNT; i++) {
        if (!(mask & (1u << i)))
            continue;
        struct slot *slot = &s->slots[i];
        if (!slot->tex && !slot->vk_image && !slot->vk_memory)
            continue;
        if (!finished) {
            pl_gpu_finish(s->vk->gpu);
            finished = true;
        }
        destroy_slot_image(s, slot);
    }
}

static bool download(struct state *s, uint32_t index, uint8_t *data, size_t len, int release_fd)
{
    if (index >= GILIGILI_SLOT_COUNT) {
        if (release_fd >= 0)
            close(release_fd);
        return false;
    }
    struct slot *slot = &s->slots[index];
    if (!slot->tex) {
        if (release_fd >= 0)
            close(release_fd);
        return false;
    }
    size_t bpp = slot->format == GILIGILI_BUF_RGBA16F ? 8 : 4;
    if (len != (size_t)slot->tex->params.w * (size_t)slot->tex->params.h * bpp) {
        if (release_fd >= 0)
            close(release_fd);
        return false;
    }
    pl_gpu gpu = s->vk->gpu;
    bool was_held = slot->external && slot->held;
    if (was_held) {
        enum release_sync_result sync = import_release_semaphore(s, slot, &release_fd);
        if (sync == RELEASE_SYNC_FAILED)
            return false;
        pl_vulkan_release_ex(gpu, pl_vulkan_release_params(
            .tex = slot->tex,
            .layout = slot->initialized ? VK_IMAGE_LAYOUT_GENERAL : VK_IMAGE_LAYOUT_UNDEFINED,
            .qf = slot->initialized ? slot_ext_qf(slot->memory_kind) : VK_QUEUE_FAMILY_IGNORED,
            .semaphore = sync == RELEASE_SYNC_IMPORTED
                ? (pl_vulkan_sem){ .sem = slot->wait_sem }
                : (pl_vulkan_sem){0},
        ));
        slot->held = false;
    } else if (release_fd >= 0) {
        close(release_fd);
    }
    bool ok = pl_tex_download(gpu, pl_tex_transfer_params(.tex = slot->tex, .ptr = data));
    if (was_held) {
        if (pl_vulkan_hold_ex(gpu, pl_vulkan_hold_params(
                .tex = slot->tex,
                .layout = VK_IMAGE_LAYOUT_GENERAL,
                .qf = slot_ext_qf(slot->memory_kind),
                .semaphore = { .sem = slot->signal_sem })))
        {
            slot->held = true;
            int discard = -1;
            VkSemaphoreGetFdInfoKHR info = {
                .sType = VK_STRUCTURE_TYPE_SEMAPHORE_GET_FD_INFO_KHR,
                .semaphore = slot->signal_sem,
                .handleType = VK_EXTERNAL_SEMAPHORE_HANDLE_TYPE_SYNC_FD_BIT,
            };
            if (s->get_sem_fd && s->get_sem_fd(s->vk->device, &info, &discard) == VK_SUCCESS && discard >= 0)
                close(discard);
            pl_gpu_finish(gpu);
        }
    }
    return ok;
}

static int init(struct libmpv_gpu_context *ctx, mpv_render_param *params)
{
    struct giligili_vk_config *cfg =
        get_mpv_render_param(params, (mpv_render_param_type)GILIGILI_VK_INIT, NULL);
    if (!cfg)
        return MPV_ERROR_INVALID_PARAMETER;
    struct state *s = ctx->priv = talloc_zero(NULL, struct state);
    if (!s)
        return MPV_ERROR_NOMEM;
    s->log = mppl_log_create(s, ctx->log);
    s->instance = pl_vk_inst_create(s->log, NULL);
    if (!s->instance)
        return MPV_ERROR_UNSUPPORTED;
    VkInstance instance = s->instance->instance;
    VkPhysicalDevice device = match_device(instance, cfg->render_fd, cfg->device_uuid,
                                           cfg->has_device_uuid);
    if (!device)
        return MPV_ERROR_UNSUPPORTED;
    const char *opt_extensions[] = {
        VK_KHR_EXTERNAL_MEMORY_FD_EXTENSION_NAME,
        VK_EXT_EXTERNAL_MEMORY_DMA_BUF_EXTENSION_NAME,
        VK_EXT_IMAGE_DRM_FORMAT_MODIFIER_EXTENSION_NAME,
        VK_EXT_QUEUE_FAMILY_FOREIGN_EXTENSION_NAME,
        VK_KHR_EXTERNAL_SEMAPHORE_FD_EXTENSION_NAME,
    };
    s->vk = pl_vulkan_create(s->log, &(struct pl_vulkan_params){
        .instance = instance,
        .device = device,
        .queue_count = 1,
        .async_transfer = false,
        .async_compute = false,
        .opt_extensions = opt_extensions,
        .num_opt_extensions = MP_ARRAY_SIZE(opt_extensions),
    });
    if (!s->vk)
        return MPV_ERROR_UNSUPPORTED;
    VkPhysicalDeviceProperties props;
    vkGetPhysicalDeviceProperties(s->vk->phys_device, &props);
    if (props.deviceType == VK_PHYSICAL_DEVICE_TYPE_CPU)
        return MPV_ERROR_UNSUPPORTED;
    s->skip_vaapi_direct = props.vendorID == 0x10de;
    s->allow_opaque_fd = cfg->allow_opaque_fd;
    s->prefer_opaque_fd = props.vendorID == 0x10de && cfg->allow_opaque_fd;
    s->get_sem_fd = (PFN_vkGetSemaphoreFdKHR)
        vkGetDeviceProcAddr(s->vk->device, "vkGetSemaphoreFdKHR");
    s->import_sem_fd = (PFN_vkImportSemaphoreFdKHR)
        vkGetDeviceProcAddr(s->vk->device, "vkImportSemaphoreFdKHR");
    s->get_mem_fd = (PFN_vkGetMemoryFdKHR)
        vkGetDeviceProcAddr(s->vk->device, "vkGetMemoryFdKHR");
    s->get_mod_props = (PFN_vkGetImageDrmFormatModifierPropertiesEXT)
        vkGetDeviceProcAddr(s->vk->device, "vkGetImageDrmFormatModifierPropertiesEXT");
    s->supports_sync_fd =
        has_vk_ext(s->vk, VK_KHR_EXTERNAL_SEMAPHORE_FD_EXTENSION_NAME) &&
        s->get_sem_fd && s->import_sem_fd;
    s->supports_dmabuf_export =
        s->supports_sync_fd &&
        has_vk_ext(s->vk, VK_KHR_EXTERNAL_MEMORY_FD_EXTENSION_NAME) &&
        has_vk_ext(s->vk, VK_EXT_EXTERNAL_MEMORY_DMA_BUF_EXTENSION_NAME) &&
        has_vk_ext(s->vk, VK_EXT_IMAGE_DRM_FORMAT_MODIFIER_EXTENSION_NAME) &&
        has_vk_ext(s->vk, VK_EXT_QUEUE_FAMILY_FOREIGN_EXTENSION_NAME) &&
        s->get_mem_fd && s->get_mod_props;
    s->supports_opaque_export =
        s->supports_sync_fd &&
        has_vk_ext(s->vk, VK_KHR_EXTERNAL_MEMORY_FD_EXTENSION_NAME) &&
        s->get_mem_fd;
    s->cache = pl_cache_create(pl_cache_params(.max_total_size = 8 * 1024 * 1024));
    pl_gpu_set_cache(s->vk->gpu, s->cache);
    s->ra.global = ctx->global;
    s->ra.log = ctx->log;
    s->ra.ra = ra_create_pl(s->vk->gpu, ctx->log);
    if (!s->ra.ra)
        return MPV_ERROR_UNSUPPORTED;
    ctx->ra_ctx = &s->ra;
    s->drm = (mpv_drm_params_v2){.fd = -1, .render_fd = cfg->render_fd};
    ra_add_native_resource(s->ra.ra, "drm_params_v2", &s->drm);
    cfg->state = s;
    cfg->max_size = s->vk->gpu->limits.max_tex_2d_dim;
    cfg->vendor_id = props.vendorID;
    cfg->compute = s->vk->gpu->glsl.compute;
    cfg->supports_dmabuf_export = s->supports_dmabuf_export;
    cfg->supports_opaque_export = s->supports_opaque_export;
    cfg->supports_sync_fd = s->supports_sync_fd;
    cfg->download = download;
    cfg->trim = trim;
    return 0;
}

static int wrap(struct libmpv_gpu_context *ctx, mpv_render_param *params, struct ra_tex **tex)
{
    struct state *s = ctx->priv;
    struct giligili_vk_output *out =
        get_mpv_render_param(params, (mpv_render_param_type)GILIGILI_VK_TARGET, NULL);
    if (!out || out->index >= GILIGILI_SLOT_COUNT || !out->width || !out->height)
        return MPV_ERROR_INVALID_PARAMETER;
    struct slot *slot = &s->slots[out->index];
    pl_gpu gpu = s->vk->gpu;
    out->ready_fd = -1;
    out->export_fd = -1;
    out->buffer_is_new = false;
    if (out->pixels) {
        if (slot->external) {
            pl_gpu_finish(gpu);
            destroy_slot_image(s, slot);
        }
        pl_fmt fmt = pl_find_named_fmt(gpu, "rgba8");
        if (!fmt || !pl_tex_recreate(gpu, &slot->tex, pl_tex_params(
                .w = (int)out->width, .h = (int)out->height, .format = fmt,
                .renderable = true, .blit_src = true, .blit_dst = true, .host_readable = true)) ||
            !mppl_wrap_tex(s->ra.ra, slot->tex, &s->target))
            return MPV_ERROR_UNSUPPORTED;
        slot->width = out->width;
        slot->height = out->height;
        slot->format = GILIGILI_BUF_RGBA8;
        s->out = out;
        *tex = &s->target;
        return 0;
    }
    if (!s->supports_sync_fd || !ensure_slot_semaphores(s, slot))
        return MPV_ERROR_UNSUPPORTED;
    if (!slot->tex || !slot->external ||
        slot->width != out->width || slot->height != out->height || slot->format != out->format)
    {
        if (slot->tex || slot->vk_image || slot->vk_memory) {
            pl_gpu_finish(gpu);
            destroy_slot_image(s, slot);
        }
        const VkImageUsageFlags usage =
            VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT |
            VK_IMAGE_USAGE_TRANSFER_SRC_BIT |
            VK_IMAGE_USAGE_TRANSFER_DST_BIT |
            VK_IMAGE_USAGE_SAMPLED_BIT;
        bool allocated = false;
        if (s->prefer_opaque_fd) {
            allocated = create_opaque_slot(s, slot, out->width, out->height, out->format, usage, out) ||
                        create_dmabuf_slot(s, slot, out->width, out->height, out->format, usage, out);
        } else {
            allocated = create_dmabuf_slot(s, slot, out->width, out->height, out->format, usage, out) ||
                        create_opaque_slot(s, slot, out->width, out->height, out->format, usage, out);
        }
        if (!allocated)
            return MPV_ERROR_UNSUPPORTED;
        slot->tex = pl_vulkan_wrap(gpu, pl_vulkan_wrap_params(
            .image = slot->vk_image,
            .width = (int)out->width,
            .height = (int)out->height,
            .format = slot_vk_format(out->format),
            .usage = usage,
        ));
        if (!slot->tex) {
            if (out->export_fd >= 0) {
                close(out->export_fd);
                out->export_fd = -1;
            }
            destroy_slot_image(s, slot);
            return MPV_ERROR_UNSUPPORTED;
        }
        slot->width = out->width;
        slot->height = out->height;
        slot->format = out->format;
        slot->slot_id = ++s->next_slot_id;
        slot->external = true;
        slot->held = true;
        slot->initialized = false;
        out->buffer_is_new = true;
    }
    out->slot_id = slot->slot_id;
    enum release_sync_result sync = import_release_semaphore(s, slot, &out->release_fd);
    if (sync == RELEASE_SYNC_FAILED)
        return MPV_ERROR_GENERIC;
    if (slot->held) {
        pl_vulkan_release_ex(gpu, pl_vulkan_release_params(
            .tex = slot->tex,
            .layout = slot->initialized ? VK_IMAGE_LAYOUT_GENERAL : VK_IMAGE_LAYOUT_UNDEFINED,
            .qf = slot->initialized ? slot_ext_qf(slot->memory_kind) : VK_QUEUE_FAMILY_IGNORED,
            .semaphore = sync == RELEASE_SYNC_IMPORTED
                ? (pl_vulkan_sem){ .sem = slot->wait_sem }
                : (pl_vulkan_sem){0},
        ));
        slot->held = false;
    }
    if (!mppl_wrap_tex(s->ra.ra, slot->tex, &s->target))
        return MPV_ERROR_UNSUPPORTED;
    s->out = out;
    *tex = &s->target;
    return 0;
}

static void done(struct libmpv_gpu_context *ctx, bool synced)
{
    struct state *s = ctx->priv;
    struct giligili_vk_output *out = s->out;
    s->out = NULL;
    if (!out)
        return;
    struct slot *slot = &s->slots[out->index];
    if (out->pixels) {
        if (download(s, out->index, out->pixels, (size_t)out->width * (size_t)out->height * 4, -1))
            out->pixels = NULL;
        return;
    }
    pl_gpu gpu = s->vk->gpu;
    if (!pl_vulkan_hold_ex(gpu, pl_vulkan_hold_params(
            .tex = slot->tex,
            .layout = VK_IMAGE_LAYOUT_GENERAL,
            .qf = slot_ext_qf(slot->memory_kind),
            .semaphore = { .sem = slot->signal_sem })))
    {
        out->ready_fd = -1;
        return;
    }
    slot->held = true;
    slot->initialized = true;
    VkSemaphoreGetFdInfoKHR info = {
        .sType = VK_STRUCTURE_TYPE_SEMAPHORE_GET_FD_INFO_KHR,
        .semaphore = slot->signal_sem,
        .handleType = VK_EXTERNAL_SEMAPHORE_HANDLE_TYPE_SYNC_FD_BIT,
    };
    if (s->get_sem_fd(s->vk->device, &info, &out->ready_fd) != VK_SUCCESS)
        out->ready_fd = -1;
}

static void destroy(struct libmpv_gpu_context *ctx)
{
    struct state *s = ctx->priv;
    if (!s)
        return;
    va_cache_clear(s);
    if (s->vk) {
        pl_gpu_finish(s->vk->gpu);
        trim(s, UINT32_MAX);
        for (int i = 0; i < GILIGILI_SLOT_COUNT; i++) {
            if (s->slots[i].signal_sem)
                vkDestroySemaphore(s->vk->device, s->slots[i].signal_sem, NULL);
            if (s->slots[i].wait_sem)
                vkDestroySemaphore(s->vk->device, s->slots[i].wait_sem, NULL);
        }
        if (s->ra.ra)
            s->ra.ra->fns->destroy(s->ra.ra);
        pl_vulkan_destroy(&s->vk);
        pl_cache_destroy(&s->cache);
    }
    pl_vk_inst_destroy(&s->instance);
    pl_log_destroy(&s->log);
}

const struct libmpv_gpu_context_fns libmpv_gpu_context_vulkan = {
    .api_name = "giligili-vulkan-v3",
    .init = init,
    .wrap_fbo = wrap,
    .done_frame = done,
    .destroy = destroy,
};
