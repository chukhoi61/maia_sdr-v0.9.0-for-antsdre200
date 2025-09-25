/*
 * Maia SDR kernel module (recording + rxbuffer)
 * Đã sửa để hỗ trợ ổn định cho spectrometer và iqstream.
 *
 * SPDX-License-Identifier: GPL-2.0-only
 */

#include <linux/atomic.h>
#include <linux/cdev.h>
#include <linux/dma-mapping.h>
#include <linux/err.h>
#include <linux/fs.h>
#include <linux/init.h>
#include <linux/io.h>
#include <linux/ioctl.h>
#include <linux/mm.h>
#include <linux/module.h>
#include <linux/of.h>
#include <linux/of_device.h>
#include <linux/of_reserved_mem.h>
#include <linux/platform_device.h>
#include <linux/uaccess.h>

#define DRIVER_NAME "maia-sdr"

static dev_t maia_sdr_device;
static struct class *maia_sdr_class;
static int maia_sdr_platform_driver_registered;

#define MAIA_SDR_MINOR_MAX 256
static DEFINE_IDA(maia_sdr_device_ida);

#define IOC_MAGIC 'M'
#define IOCTL_CACHEINV _IOW(IOC_MAGIC, 0, int)

/* ------------ recording drvdata ------------ */
struct maia_sdr_recording_drvdata {
	struct cdev cdev;
	dev_t device_number;
	struct device *device;       /* class device (/sys/class/maia-sdr/...) */
	phys_addr_t mem_base_addr;
	phys_addr_t mem_size;
};

/* ------------ rxbuffer drvdata ------------ */
struct maia_sdr_rxbuffer_drvdata {
	struct cdev cdev;
	dev_t device_number;
	struct device *device;       /* class device (/sys/class/maia-sdr/...) */
	phys_addr_t mem_base_addr;
	phys_addr_t buffer_size;
	unsigned int num_buffers;

	/* mmap bookkeeping */
	int mmap_done;
	unsigned long vm_start;      /* user VA base when mmap() */
};

/* ARMv7 cache helpers provided by arch/arm */
extern void v7_dma_inv_range(unsigned long start, unsigned long end);       /* L1 by VA */
extern void arm_cache_outer_inv_range(phys_addr_t start, phys_addr_t end);  /* L2 by PA */

/* ========================================================================== */
/*                            recording char dev                               */
/* ========================================================================== */

static int maia_sdr_recording_open(struct inode *inode, struct file *file)
{
	struct maia_sdr_recording_drvdata *d =
		container_of(inode->i_cdev, struct maia_sdr_recording_drvdata, cdev);
	file->private_data = d;
	return 0;
}

static int maia_sdr_recording_mmap(struct file *file, struct vm_area_struct *vma)
{
	const struct maia_sdr_recording_drvdata *d = file->private_data;
	unsigned long size = vma->vm_end - vma->vm_start;
	phys_addr_t offset = (phys_addr_t)vma->vm_pgoff << PAGE_SHIFT;
	int ret;
	const unsigned long pte_mask = L_PTE_RDONLY | L_PTE_XN;

	if ((pgprot_val(vma->vm_page_prot) & pte_mask) != pte_mask)
		return -EPERM;

	if ((offset > d->mem_size) || (size > d->mem_size - offset))
		return -EINVAL;

	/* map non-cached để user-space thấy dữ liệu mới từ DMA */
	vma->vm_page_prot = pgprot_noncached(vma->vm_page_prot);

	ret = remap_pfn_range(vma, vma->vm_start,
			      (d->mem_base_addr >> PAGE_SHIFT) + vma->vm_pgoff,
			      size, vma->vm_page_prot);
	if (ret)
		return ret;

	/* Invalidate cache (an toàn, không bắt buộc nếu đã non-cached) */
	v7_dma_inv_range(vma->vm_start, vma->vm_end);
	arm_cache_outer_inv_range(d->mem_base_addr + offset,
				  d->mem_base_addr + offset + size);
	return 0;
}

static const struct file_operations recording_fops = {
	.owner = THIS_MODULE,
	.open  = maia_sdr_recording_open,
	.mmap  = maia_sdr_recording_mmap,
};

/* ========================================================================== */
/*                             rxbuffer char dev                               */
/* ========================================================================== */

static void maia_sdr_rxbuffer_vm_close(struct vm_area_struct *vma)
{
	struct maia_sdr_rxbuffer_drvdata *d = vma->vm_private_data;
	d->mmap_done = 0;
}

static const struct vm_operations_struct maia_sdr_rxbuffer_vm_ops = {
	.close = maia_sdr_rxbuffer_vm_close,
};

static int maia_sdr_rxbuffer_open(struct inode *inode, struct file *file)
{
	struct maia_sdr_rxbuffer_drvdata *d =
		container_of(inode->i_cdev, struct maia_sdr_rxbuffer_drvdata, cdev);
	file->private_data = d;
	return 0;
}

static int maia_sdr_rxbuffer_mmap(struct file *file, struct vm_area_struct *vma)
{
	struct maia_sdr_rxbuffer_drvdata *d = file->private_data;
	unsigned long size = vma->vm_end - vma->vm_start;
	phys_addr_t offset = (phys_addr_t)vma->vm_pgoff << PAGE_SHIFT;
	const unsigned long pte_mask = L_PTE_RDONLY | L_PTE_XN;
	unsigned long max_size = d->buffer_size * d->num_buffers;
	int ret;

	if (d->mmap_done)
		return -EINVAL; /* chỉ cho phép mmap một lần */

	if ((pgprot_val(vma->vm_page_prot) & pte_mask) != pte_mask)
		return -EPERM;

	if ((offset > max_size) || (size > max_size - offset))
		return -EINVAL;

	/* non-cached để thấy dữ liệu mới từ DMA */
	vma->vm_page_prot = pgprot_noncached(vma->vm_page_prot);

	ret = remap_pfn_range(vma, vma->vm_start,
			      (d->mem_base_addr >> PAGE_SHIFT) + vma->vm_pgoff,
			      size, vma->vm_page_prot);
	if (ret)
		return ret;

	d->mmap_done = 1;
	d->vm_start = vma->vm_start;
	vma->vm_private_data = d;
	vma->vm_ops = &maia_sdr_rxbuffer_vm_ops;
	return 0;
}

/* Invalidate caches cho một buffer index. */
static int maia_sdr_rxbuffer_cacheinv(const struct maia_sdr_rxbuffer_drvdata *d,
				      unsigned int num_buffer)
{
	unsigned long offset;
	phys_addr_t pstart;

	if (num_buffer >= d->num_buffers)
		return -EINVAL;

	offset = d->buffer_size * num_buffer;
	pstart = d->mem_base_addr + offset;

	/* L1 theo VA: chỉ khi đã có mmap (biết vm_start hợp lệ) */
	if (d->mmap_done) {
		unsigned long vstart = d->vm_start + offset;
		v7_dma_inv_range(vstart, vstart + d->buffer_size);
	}

	/* L2 theo PA: luôn làm được */
	arm_cache_outer_inv_range(pstart, pstart + d->buffer_size);
	return 0;
}

static long maia_sdr_rxbuffer_ioctl(struct file *file, unsigned int cmd,
				    unsigned long arg)
{
	struct maia_sdr_rxbuffer_drvdata *d = file->private_data;

	switch (cmd) {
	case IOCTL_CACHEINV:
		return maia_sdr_rxbuffer_cacheinv(d, (unsigned int)arg);
	default:
		return -ENOTTY;
	}
}

static const struct file_operations rxbuffer_fops = {
	.owner          = THIS_MODULE,
	.open           = maia_sdr_rxbuffer_open,
	.mmap           = maia_sdr_rxbuffer_mmap,
	.unlocked_ioctl = maia_sdr_rxbuffer_ioctl,
};

/* ========================================================================== */
/*                                   sysfs                                    */
/* ========================================================================== */

static ssize_t recording_base_address_show(struct device *dev,
					   struct device_attribute *attr,
					   char *buf)
{
	struct maia_sdr_recording_drvdata *d = dev_get_drvdata(dev);
	return sprintf(buf, "0x%08llx\n", (unsigned long long)d->mem_base_addr);
}

static ssize_t recording_size_show(struct device *dev,
				   struct device_attribute *attr, char *buf)
{
	struct maia_sdr_recording_drvdata *d = dev_get_drvdata(dev);
	return sprintf(buf, "0x%08llx\n", (unsigned long long)d->mem_size);
}

static DEVICE_ATTR(recording_base_address, 0444, recording_base_address_show, NULL);
static DEVICE_ATTR(recording_size, 0444, recording_size_show, NULL);

static ssize_t rxbuffer_size_show(struct device *dev,
				  struct device_attribute *attr, char *buf)
{
	struct maia_sdr_rxbuffer_drvdata *d = dev_get_drvdata(dev);
	return sprintf(buf, "0x%08llx\n", (unsigned long long)d->buffer_size);
}

static ssize_t rxbuffer_num_buffers_show(struct device *dev,
					 struct device_attribute *attr,
					 char *buf)
{
	struct maia_sdr_rxbuffer_drvdata *d = dev_get_drvdata(dev);
	return sprintf(buf, "%u\n", d->num_buffers);
}

static DEVICE_ATTR(buffer_size, 0444, rxbuffer_size_show, NULL);
static DEVICE_ATTR(num_buffers, 0444, rxbuffer_num_buffers_show, NULL);

/* ========================================================================== */
/*                              probe / remove                                */
/* ========================================================================== */

enum maia_sdr_device_type {
	MAIA_SDR_RECORDING,
	MAIA_SDR_RXBUFFER,
};

struct maia_sdr_device_data {
	enum maia_sdr_device_type type;
};

static const struct maia_sdr_device_data maia_sdr_devdata[] = {
	[MAIA_SDR_RECORDING] = { .type = MAIA_SDR_RECORDING },
	[MAIA_SDR_RXBUFFER ] = { .type = MAIA_SDR_RXBUFFER  },
};

static int maia_sdr_probe_recording(struct platform_device *pdev)
{
	int ret, minor = -1;
	int cdev_added = 0, sysfs1 = 0, sysfs2 = 0;
	struct maia_sdr_recording_drvdata *d;
	struct device_node *mem_np;
	struct reserved_mem *rmem;

	d = devm_kzalloc(&pdev->dev, sizeof(*d), GFP_KERNEL);
	if (!d) return -ENOMEM;

	mem_np = of_parse_phandle(pdev->dev.of_node, "memory-region", 0);
	if (!mem_np) return -ENODEV;
	rmem = of_reserved_mem_lookup(mem_np);
	if (!rmem) return -ENODEV;

	d->mem_base_addr = rmem->base;
	d->mem_size      = rmem->size;

	cdev_init(&d->cdev, &recording_fops);
	d->cdev.owner = THIS_MODULE;

	minor = ida_simple_get(&maia_sdr_device_ida, 0, MAIA_SDR_MINOR_MAX, GFP_KERNEL);
	if (minor < 0) { ret = minor; goto err; }

	d->device_number = MKDEV(MAJOR(maia_sdr_device), minor);

	ret = cdev_add(&d->cdev, d->device_number, 1);
	if (ret) goto err;
	cdev_added = 1;

	d->device = device_create(maia_sdr_class, &pdev->dev,
				  d->device_number, d,
				  pdev->dev.of_node->name);
	if (IS_ERR(d->device)) { ret = PTR_ERR(d->device); goto err; }

	/* Gắn attribute vào class device đúng chỗ /sys/class/maia-sdr/<node>/... */
	ret = device_create_file(d->device, &dev_attr_recording_base_address);
	if (ret) goto err;
	sysfs1 = 1;

	ret = device_create_file(d->device, &dev_attr_recording_size);
	if (ret) goto err;
	sysfs2 = 1;

	platform_set_drvdata(pdev, d);
	return 0;

err:
	if (sysfs2) device_remove_file(d->device, &dev_attr_recording_size);
	if (sysfs1) device_remove_file(d->device, &dev_attr_recording_base_address);
	if (cdev_added) cdev_del(&d->cdev);
	if (minor >= 0) ida_simple_remove(&maia_sdr_device_ida, minor);
	return ret ? ret : -EINVAL;
}

static int maia_sdr_probe_rxbuffer(struct platform_device *pdev)
{
	int ret, minor = -1;
	int cdev_added = 0, sysfs1 = 0, sysfs2 = 0;
	struct maia_sdr_rxbuffer_drvdata *d;
	struct device_node *mem_np;
	struct reserved_mem *rmem;
	u32 buffer_size;

	d = devm_kzalloc(&pdev->dev, sizeof(*d), GFP_KERNEL);
	if (!d) return -ENOMEM;

	ret = of_property_read_u32(pdev->dev.of_node, "buffer-size", &buffer_size);
	if (ret) return ret;
	d->buffer_size = buffer_size;

	mem_np = of_parse_phandle(pdev->dev.of_node, "memory-region", 0);
	if (!mem_np) return -ENODEV;
	rmem = of_reserved_mem_lookup(mem_np);
	if (!rmem) return -ENODEV;

	if (rmem->size % d->buffer_size) return -EINVAL;

	d->mem_base_addr = rmem->base;
	d->num_buffers   = rmem->size / d->buffer_size;

	cdev_init(&d->cdev, &rxbuffer_fops);
	d->cdev.owner = THIS_MODULE;

	minor = ida_simple_get(&maia_sdr_device_ida, 0, MAIA_SDR_MINOR_MAX, GFP_KERNEL);
	if (minor < 0) { ret = minor; goto err; }

	d->device_number = MKDEV(MAJOR(maia_sdr_device), minor);

	ret = cdev_add(&d->cdev, d->device_number, 1);
	if (ret) goto err;
	cdev_added = 1;

	d->device = device_create(maia_sdr_class, &pdev->dev,
				  d->device_number, d,
				  pdev->dev.of_node->name);
	if (IS_ERR(d->device)) { ret = PTR_ERR(d->device); goto err; }

	/* Gắn attribute vào class device */
	ret = device_create_file(d->device, &dev_attr_buffer_size);
	if (ret) goto err;
	sysfs1 = 1;

	ret = device_create_file(d->device, &dev_attr_num_buffers);
	if (ret) goto err;
	sysfs2 = 1;

	platform_set_drvdata(pdev, d);
	return 0;

err:
	if (sysfs2) device_remove_file(d->device, &dev_attr_num_buffers);
	if (sysfs1) device_remove_file(d->device, &dev_attr_buffer_size);
	if (cdev_added) cdev_del(&d->cdev);
	if (minor >= 0) ida_simple_remove(&maia_sdr_device_ida, minor);
	return ret ? ret : -EINVAL;
}

static int maia_sdr_remove_recording(struct platform_device *pdev)
{
	struct maia_sdr_recording_drvdata *d = platform_get_drvdata(pdev);

	device_remove_file(d->device, &dev_attr_recording_size);
	device_remove_file(d->device, &dev_attr_recording_base_address);
	device_destroy(maia_sdr_class, d->device_number);
	cdev_del(&d->cdev);
	ida_simple_remove(&maia_sdr_device_ida, MINOR(d->device_number));
	return 0;
}

static int maia_sdr_remove_rxbuffer(struct platform_device *pdev)
{
	struct maia_sdr_rxbuffer_drvdata *d = platform_get_drvdata(pdev);

	device_remove_file(d->device, &dev_attr_num_buffers);
	device_remove_file(d->device, &dev_attr_buffer_size);
	device_destroy(maia_sdr_class, d->device_number);
	cdev_del(&d->cdev);
	ida_simple_remove(&maia_sdr_device_ida, MINOR(d->device_number));
	return 0;
}

static const struct of_device_id maia_sdr_of_match[] = {
	{ .compatible = "maia-sdr,recording", .data = &maia_sdr_devdata[MAIA_SDR_RECORDING] },
	{ .compatible = "maia-sdr,rxbuffer",  .data = &maia_sdr_devdata[MAIA_SDR_RXBUFFER]  },
	{ /* sentinel */ }
};
MODULE_DEVICE_TABLE(of, maia_sdr_of_match);

static int maia_sdr_probe(struct platform_device *pdev)
{
	const struct of_device_id *of_id = of_match_device(maia_sdr_of_match, &pdev->dev);
	const struct maia_sdr_device_data *devdata;

	if (!of_id)
		return -EINVAL;

	devdata = of_id->data;

	switch (devdata->type) {
	case MAIA_SDR_RECORDING:
		return maia_sdr_probe_recording(pdev);
	case MAIA_SDR_RXBUFFER:
		return maia_sdr_probe_rxbuffer(pdev);
	default:
		return -EINVAL;
	}
}

static int maia_sdr_remove(struct platform_device *pdev)
{
	const struct of_device_id *of_id = of_match_device(maia_sdr_of_match, &pdev->dev);
	const struct maia_sdr_device_data *devdata;

	if (!of_id)
		return -EINVAL;

	devdata = of_id->data;

	switch (devdata->type) {
	case MAIA_SDR_RECORDING:
		return maia_sdr_remove_recording(pdev);
	case MAIA_SDR_RXBUFFER:
		return maia_sdr_remove_rxbuffer(pdev);
	default:
		return -EINVAL;
	}
}

static struct platform_driver maia_sdr_platform_driver = {
	.probe  = maia_sdr_probe,
	.remove = maia_sdr_remove,
	.driver = {
		.owner = THIS_MODULE,
		.name  = DRIVER_NAME,
		.of_match_table = maia_sdr_of_match,
	},
};

/* ========================================================================== */
/*                               module init/exit                              */
/* ========================================================================== */

static void maia_sdr_cleanup(void)
{
	if (maia_sdr_platform_driver_registered)
		platform_driver_unregister(&maia_sdr_platform_driver);
	if (!IS_ERR_OR_NULL(maia_sdr_class))
		class_destroy(maia_sdr_class);
	if (maia_sdr_device)
		unregister_chrdev_region(maia_sdr_device, MAIA_SDR_MINOR_MAX);
}

static int __init maia_sdr_init(void)
{
	int ret;

	ret = alloc_chrdev_region(&maia_sdr_device, 0, MAIA_SDR_MINOR_MAX, DRIVER_NAME);
	if (ret < 0)
		return ret;

	maia_sdr_class = class_create(THIS_MODULE, DRIVER_NAME);
	if (IS_ERR(maia_sdr_class)) {
		unregister_chrdev_region(maia_sdr_device, MAIA_SDR_MINOR_MAX);
		return PTR_ERR(maia_sdr_class);
	}

	ret = platform_driver_register(&maia_sdr_platform_driver);
	if (ret < 0) {
		class_destroy(maia_sdr_class);
		unregister_chrdev_region(maia_sdr_device, MAIA_SDR_MINOR_MAX);
		return ret;
	}
	maia_sdr_platform_driver_registered = 1;
	return 0;
}

static void __exit maia_sdr_exit(void)
{
	maia_sdr_cleanup();
}

module_init(maia_sdr_init);
module_exit(maia_sdr_exit);

MODULE_LICENSE("GPL");
MODULE_DESCRIPTION("Maia SDR kernel module (recording + rxbuffer)");
MODULE_AUTHOR("Daniel Estevez <daniel@destevez.net>");

