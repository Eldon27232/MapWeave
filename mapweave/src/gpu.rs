//! One Vulkan 1.0 compute dispatch per pair table. Dynamic loading keeps the
//! executable usable on systems without a Vulkan runtime.
use ash::{Device, Entry, Instance, vk};
use std::{error::Error, io::Cursor, mem::size_of_val, ptr, slice};

type Run<T> = Result<T, Box<dyn Error>>;

struct Context(Instance);
impl Drop for Context {
    fn drop(&mut self) {
        unsafe { self.0.destroy_instance(None) }
    }
}

// A dispatch owns its device and every allocation on it. Vulkan permits null
// handles in vkDestroy* / vkFreeMemory, including partial setup on failure.
struct Job {
    d: Device,
    pool: vk::CommandPool,
    desc_pool: vk::DescriptorPool,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    shader: vk::ShaderModule,
    pipe: vk::Pipeline,
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
}

impl Job {
    fn new(d: Device) -> Self {
        Self {
            d,
            pool: Default::default(),
            desc_pool: Default::default(),
            set_layout: Default::default(),
            layout: Default::default(),
            shader: Default::default(),
            pipe: Default::default(),
            buffer: Default::default(),
            memory: Default::default(),
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        unsafe {
            let d = &self.d;
            d.destroy_command_pool(self.pool, None);
            d.destroy_pipeline(self.pipe, None);
            d.destroy_shader_module(self.shader, None);
            d.destroy_pipeline_layout(self.layout, None);
            d.destroy_descriptor_pool(self.desc_pool, None);
            d.destroy_descriptor_set_layout(self.set_layout, None);
            d.destroy_buffer(self.buffer, None);
            d.free_memory(self.memory, None);
            d.destroy_device(None);
        }
    }
}

pub fn nearest(points: &[[f32; 4]], queries: &[[f32; 4]]) -> Result<Vec<[u32; 8]>, String> {
    if queries.is_empty() {
        return Ok(Vec::new());
    }
    if points.is_empty() {
        return Ok(vec![[u32::MAX; 8]; queries.len()]);
    }
    run(points, queries).map_err(|e| e.to_string())
}

fn run(points: &[[f32; 4]], queries: &[[f32; 4]]) -> Run<Vec<[u32; 8]>> {
    // The loader and instance outlive the device. The queue is private to this
    // call and idle before host readback and object teardown.
    unsafe {
        let entry = Entry::load()?;
        let ctx = Context(entry.create_instance(&vk::InstanceCreateInfo::default(), None)?);
        let instance = &ctx.0;
        let (pd, props, fam) = instance
            .enumerate_physical_devices()?
            .into_iter()
            .filter_map(|pd| {
                let props = instance.get_physical_device_properties(pd);
                let fam = instance
                    .get_physical_device_queue_family_properties(pd)
                    .iter()
                    .position(|q| q.queue_flags.contains(vk::QueueFlags::COMPUTE))?;
                Some((pd, props, fam as u32))
            })
            .min_by_key(|(_, props, _)| match props.device_type {
                vk::PhysicalDeviceType::DISCRETE_GPU => 0,
                vk::PhysicalDeviceType::INTEGRATED_GPU => 1,
                _ => 2,
            })
            .ok_or("no Vulkan compute queue")?;
        let groups = u32::try_from(queries.len().div_ceil(64))?;
        let sizes = [
            size_of_val(points) as u64,
            size_of_val(queries) as u64,
            queries.len() as u64 * 32,
        ];
        if sizes
            .iter()
            .any(|&s| s > u64::from(props.limits.max_storage_buffer_range))
            || groups > props.limits.max_compute_work_group_count[0]
        {
            return Err("table exceeds Vulkan device limits".into());
        }
        eprintln!(
            "Vulkan Compute: {}",
            props.device_name_as_c_str()?.to_string_lossy()
        );
        let qci = [vk::DeviceQueueCreateInfo::default()
            .queue_family_index(fam)
            .queue_priorities(&[1.0])];
        let mut job = Job::new(instance.create_device(
            pd,
            &vk::DeviceCreateInfo::default().queue_create_infos(&qci),
            None,
        )?);
        let d = &job.d;
        let queue = d.get_device_queue(fam, 0);

        // Three aligned non-overlapping ranges share one host-coherent buffer.
        let align = props.limits.min_storage_buffer_offset_alignment;
        let qoff = sizes[0].next_multiple_of(align);
        let roff = qoff + sizes[1].next_multiple_of(align);
        let total = roff + sizes[2];
        job.buffer = d.create_buffer(
            &vk::BufferCreateInfo::default()
                .size(total)
                .usage(vk::BufferUsageFlags::STORAGE_BUFFER),
            None,
        )?;
        let req = d.get_buffer_memory_requirements(job.buffer);
        let mem = instance.get_physical_device_memory_properties(pd);
        use vk::MemoryPropertyFlags as M;
        let mt = (0..mem.memory_type_count)
            .filter(|&i| {
                (req.memory_type_bits & (1 << i)) != 0
                    && mem.memory_types[i as usize]
                        .property_flags
                        .contains(M::HOST_VISIBLE | M::HOST_COHERENT)
            })
            .max_by_key(|&i| {
                mem.memory_types[i as usize]
                    .property_flags
                    .contains(M::DEVICE_LOCAL)
            })
            .ok_or("no coherent host-visible Vulkan storage memory")?;
        job.memory = d.allocate_memory(
            &vk::MemoryAllocateInfo::default()
                .allocation_size(req.size)
                .memory_type_index(mt),
            None,
        )?;
        d.bind_buffer_memory(job.buffer, job.memory, 0)?;
        let mapped = d
            .map_memory(job.memory, 0, total, vk::MemoryMapFlags::empty())?
            .cast::<u8>();
        ptr::copy_nonoverlapping(points.as_ptr().cast::<u8>(), mapped, sizes[0] as usize);
        ptr::copy_nonoverlapping(
            queries.as_ptr().cast::<u8>(),
            mapped.add(qoff as usize),
            sizes[1] as usize,
        );
        d.unmap_memory(job.memory);

        let ty = vk::DescriptorType::STORAGE_BUFFER;
        let stage = vk::ShaderStageFlags::COMPUTE;
        let bindings = [0, 1, 2].map(|i| {
            vk::DescriptorSetLayoutBinding::default()
                .binding(i)
                .descriptor_type(ty)
                .descriptor_count(1)
                .stage_flags(stage)
        });
        job.set_layout = d.create_descriptor_set_layout(
            &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
            None,
        )?;
        let pool_sizes = [vk::DescriptorPoolSize::default().ty(ty).descriptor_count(3)];
        job.desc_pool = d.create_descriptor_pool(
            &vk::DescriptorPoolCreateInfo::default()
                .max_sets(1)
                .pool_sizes(&pool_sizes),
            None,
        )?;
        let layouts = [job.set_layout];
        let set = d.allocate_descriptor_sets(
            &vk::DescriptorSetAllocateInfo::default()
                .descriptor_pool(job.desc_pool)
                .set_layouts(&layouts),
        )?[0];
        let infos = [0, 1, 2].map(|i| {
            vk::DescriptorBufferInfo::default()
                .buffer(job.buffer)
                .offset([0, qoff, roff][i])
                .range(sizes[i])
        });
        let writes = [0, 1, 2].map(|i| {
            vk::WriteDescriptorSet::default()
                .dst_set(set)
                .dst_binding(i as u32)
                .descriptor_type(ty)
                .buffer_info(slice::from_ref(&infos[i]))
        });
        d.update_descriptor_sets(&writes, &[]);
        let push = [vk::PushConstantRange::default().stage_flags(stage).size(8)];
        job.layout = d.create_pipeline_layout(
            &vk::PipelineLayoutCreateInfo::default()
                .set_layouts(&layouts)
                .push_constant_ranges(&push),
            None,
        )?;
        let code = ash::util::read_spv(&mut Cursor::new(include_bytes!("pairs.spv")))?;
        job.shader =
            d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&code), None)?;
        let cs = vk::PipelineShaderStageCreateInfo::default()
            .stage(stage)
            .module(job.shader)
            .name(c"main");
        let ci = [vk::ComputePipelineCreateInfo::default()
            .layout(job.layout)
            .stage(cs)];
        job.pipe = d
            .create_compute_pipelines(vk::PipelineCache::null(), &ci, None)
            .map_err(|(_, e)| e)?[0];

        job.pool = d.create_command_pool(
            &vk::CommandPoolCreateInfo::default().queue_family_index(fam),
            None,
        )?;
        let cmd = d.allocate_command_buffers(
            &vk::CommandBufferAllocateInfo::default()
                .command_pool(job.pool)
                .command_buffer_count(1),
        )?[0];
        d.begin_command_buffer(
            cmd,
            &vk::CommandBufferBeginInfo::default()
                .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
        )?;
        let bp = vk::PipelineBindPoint::COMPUTE;
        d.cmd_bind_pipeline(cmd, bp, job.pipe);
        d.cmd_bind_descriptor_sets(cmd, bp, job.layout, 0, &[set], &[]);
        let counts = [
            (points.len() as u32).to_ne_bytes(),
            (queries.len() as u32).to_ne_bytes(),
        ];
        d.cmd_push_constants(cmd, job.layout, stage, 0, counts.as_flattened());
        d.cmd_dispatch(cmd, groups, 1, 1);
        let barrier = vk::MemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::SHADER_WRITE)
            .dst_access_mask(vk::AccessFlags::HOST_READ);
        d.cmd_pipeline_barrier(
            cmd,
            vk::PipelineStageFlags::COMPUTE_SHADER,
            vk::PipelineStageFlags::HOST,
            vk::DependencyFlags::empty(),
            &[barrier],
            &[],
            &[],
        );
        d.end_command_buffer(cmd)?;
        d.queue_submit(
            queue,
            &[vk::SubmitInfo::default().command_buffers(&[cmd])],
            vk::Fence::null(),
        )?;
        d.queue_wait_idle(queue)?;
        let mut out = vec![[u32::MAX; 8]; queries.len()];
        let mapped = d
            .map_memory(job.memory, 0, total, vk::MemoryMapFlags::empty())?
            .cast::<u8>();
        ptr::copy_nonoverlapping(
            mapped.add(roff as usize),
            out.as_mut_ptr().cast::<u8>(),
            sizes[2] as usize,
        );
        d.unmap_memory(job.memory);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::nearest;
    #[test]
    #[ignore = "requires a Vulkan compute device"]
    fn vulkan_penalties_ties_and_short_tables() {
        let points = [
            [0.0, 0.0, 0.0, 0.5],
            [0.0, 0.5, 0.0, 0.0],
            [0.5, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ];
        let queries = [[0.0; 4], [0.0, 0.0, 1.0, 0.0]];
        let hits = nearest(&points, &queries).unwrap();
        assert_eq!(&hits[0][..4], &[1, 2, 0, 3]);
        assert_eq!(&hits[1][..4], &[3, 1, 2, 0]);
        assert!(hits.iter().all(|hit| hit[4..] == [u32::MAX; 4]));
    }
}
