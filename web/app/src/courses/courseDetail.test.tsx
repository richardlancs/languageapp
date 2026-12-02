import { render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '../api/client';
import { coursesApi, isCourseId } from './api';
import { CourseDetailPage } from './CourseDetailPage';

function at(id: string) {
  return render(
    <MemoryRouter initialEntries={[`/courses/${id}`]}>
      <Routes>
        <Route path="/courses/:courseId" element={<CourseDetailPage />} />
      </Routes>
    </MemoryRouter>,
  );
}

describe('course not found', () => {
  beforeEach(() => vi.restoreAllMocks());

  it('treats anything but a slug as not found, without asking the server', () => {
    expect(isCourseId('r-and-l')).toBe(true);
    expect(isCourseId('nope')).toBe(true);
    expect(isCourseId('not a/course')).toBe(false);
    expect(isCourseId('')).toBe(false);
    const get = vi.spyOn(coursesApi, 'get');
    at('%E0%A4%A');
    expect(get).not.toHaveBeenCalled();
    expect(screen.getByRole('heading', { name: "This course doesn't exist" })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'All courses' })).toHaveAttribute('href', '/courses');
  });

  it('an unknown course says so and links back to Courses', async () => {
    const get = vi.spyOn(coursesApi, 'get').mockRejectedValue(new ApiError(404, 'not_found', null));
    at('nope');
    expect(await screen.findByRole('heading', { name: "This course doesn't exist" })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'All courses' })).toHaveAttribute('href', '/courses');
    expect(get).toHaveBeenCalledTimes(1);
  });

  it('a 400 for a malformed id reads as not found too', async () => {
    vi.spyOn(coursesApi, 'get').mockRejectedValue(new ApiError(400, 'bad_request', null));
    at('x');
    await waitFor(() => expect(screen.getByRole('heading', { name: "This course doesn't exist" })).toBeInTheDocument());
  });
});
